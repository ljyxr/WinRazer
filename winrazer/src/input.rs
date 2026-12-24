// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Button remapping and gesture recognition via a low-level Windows mouse hook. // 通过 Windows 底层鼠标钩子实现按键重映射与手势识别
// Port of the CGEvent-tap portions of MacRazer to WH_MOUSE_LL + SendInput. // 由 MacRazer 的 CGEvent-tap 移植到 WH_MOUSE_LL + SendInput
//
// Design: the hook callback is kept minimal (only record timestamps and      // 设计原则：钩子回调保持极简，仅记录时间戳与位移
// movement); gestures are decoded on the hook thread with a tiny state machine. // 手势在钩子线程内用小型状态机解码
// No polling loop, no allocations in the common path.                       // 无轮询循环、热路径无堆分配，保证低开销

use serde::{Deserialize, Serialize};                              // 引入序列化/反序列化派生宏
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64};        // 引入原子类型，实现无锁线程间共享
use std::sync::Arc;                                               // 引入引用计数智能指针，跨线程共享状态

/// An action a side button (or gesture direction) can be remapped to. // 侧键或手势方向可重映射到的动作类型
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] // 派生克隆、调试、默认值、比较与 JSON 序列化
#[serde(tag = "type", rename_all = "lowercase")]                  // 用 type 字段区分变体，标签全小写（如 {"type":"keys","vks":[...]}）
pub enum ButtonAction {                                           // 动作枚举
    #[default]                                                    // 默认动作：不执行任何操作
    None,                                                         // 保持侧键原始行为/禁用映射
    /// Send a keyboard shortcut (VK codes), e.g. Ctrl+C -> [0x11, 0x43]. // 发送键盘组合键（虚拟键码）
    Keys { vks: Vec<u8> },                                        // vks 依次按下再逆序抬起
    /// Simulate a mouse click button (VK_LBUTTON etc).            // 模拟鼠标按键点击
    Click { vk: u8 },                                             // vk 为鼠标虚拟键码
    /// Media / volume key.                                        // 媒体/音量键
    Media { vk: u8 },                                             // 通过 SendInput 发送扩展键
    /// Cycle DPI stage (handled by controller, signalled via counter). // 切换到下一档 DPI
    DpiNext,                                                      // 通过原子计数器通知控制器执行切换
}

/// Gesture actions for the four directions.                       // 四方向手势映射表
#[derive(Clone, Debug, Default, Serialize, Deserialize)]           // 派生克隆、调试、默认值与 JSON 序列化
pub struct GestureMap {                                           // 上/下/左/右各绑定一个动作
    #[serde(default)]                                             // 缺失字段时回退到 ButtonAction::default()
    pub up: ButtonAction,                                         // 向上甩动触发的动作
    #[serde(default)]                                             // 缺失字段时回退默认值
    pub down: ButtonAction,                                       // 向下甩动触发的动作
    #[serde(default)]                                             // 缺失字段时回退默认值
    pub left: ButtonAction,                                       // 向左甩动触发的动作
    #[serde(default)]                                             // 缺失字段时回退默认值
    pub right: ButtonAction,                                      // 向右甩动触发的动作
}

/// Shared state for the gesture recognizer.                       // 手势识别器跨线程共享状态
#[derive(Debug, Default)]                                         // 派生调试输出与默认值
pub struct GestureState {                                         // 记录按下时刻、起点坐标与激活标记
    pub down_at_ms: AtomicU64,                                    // 按下时的毫秒时间戳，用于判定长按/超时
    pub down_x: AtomicI32,                                        // 按下时的屏幕 X 坐标
    pub down_y: AtomicI32,                                        // 按下时的屏幕 Y 坐标
    pub active: Arc<AtomicBool>,                                  // 手势窗口是否处于激活状态
    pub triggered: Arc<AtomicBool>,                               // 本次按下是否已触发过手势，防止重复触发
}

/// Recognize a gesture from a start point, current point and threshold. // 根据相对位移与阈值判定手势方向
/// Returns the direction index (0=up,1=down,2=left,3=right) or None. // 返回方向索引 0上/1下/2左/3右，未达阈值返回 None
pub fn recognize_gesture(dx: i32, dy: i32, threshold: i32) -> Option<usize> { // 纯函数，便于单元测试
    let ax = dx.abs();                                            // 水平位移绝对值
    let ay = dy.abs();                                            // 垂直位移绝对值
    if ax.max(ay) < threshold {                                   // 两轴最大位移都未超过阈值时视为普通移动
        return None;                                              // 不识别为手势
    }                                                             // 阈值判断结束
    if ax > ay {                                                  // 水平位移占主导，判定左右方向
        Some(if dx > 0 { 3 } else { 2 })                          // 向右为 3，向左为 2
    } else {                                                      // 垂直位移占主导，判定上下方向
        Some(if dy > 0 { 1 } else { 0 })                          // 屏幕坐标向下为正：向下为 1，向上为 0
    }                                                             // 方向判定结束
}

/// Shared counters used to signal the controller from the low-level hook. // 钩子线程向控制器传递信号的原子计数器
#[derive(Debug, Default)]                                         // 派生调试输出与默认值
pub struct HookSignals {                                          // 通过计数变化实现无锁通知
    pub dpi_next: Arc<AtomicU64>,                                 // 每次请求切换 DPI 档位自增 1
    pub gesture_count: Arc<AtomicU64>,                            // 每次识别到手势自增 1，用于统计与调试
}

#[cfg(test)]                                                      // 仅在测试编译时包含以下模块
mod tests {                                                       // 单元测试集合
    use super::*;                                                 // 导入上层模块的所有定义

    #[test]                                                       // 测试用例：四方向识别与阈值
    fn gesture_directions() {                                     // 验证 dx/dy 到方向索引的映射
        assert_eq!(recognize_gesture(0, -60, 50), Some(0));       // 向上 60 像素 → 0(up)
        assert_eq!(recognize_gesture(0, 60, 50), Some(1));        // 向下 60 像素 → 1(down)
        assert_eq!(recognize_gesture(-60, 0, 50), Some(2));       // 向左 60 像素 → 2(left)
        assert_eq!(recognize_gesture(60, 0, 50), Some(3));        // 向右 60 像素 → 3(right)
        assert_eq!(recognize_gesture(10, 10, 50), None);          // 位移小于阈值 → 不触发
    }                                                             // 用例结束

    #[test]                                                       // 测试用例：动作序列化往返
    fn button_action_serde() {                                    // 验证 JSON 编解码一致性
        let a = ButtonAction::Keys { vks: vec![0x11, 0x43] };     // 构造 Ctrl+C 组合键动作
        let json = serde_json::to_string(&a).unwrap();            // 序列化为 JSON 字符串
        let back: ButtonAction = serde_json::from_str(&json).unwrap(); // 反序列化回动作枚举
        assert_eq!(back, a);                                      // 断言往返后完全相等
    }                                                             // 用例结束
}                                                                 // 测试模块结束
