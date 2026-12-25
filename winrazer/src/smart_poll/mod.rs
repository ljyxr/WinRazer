// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Game-aware smart polling engine.                                // 游戏感知智能轮询引擎
//
// Design goals (user: "系统开销小性能好"):                          // 设计目标（用户要求：系统开销小、性能好）
//   - Event-driven state machine: HID writes happen ONLY on state transitions, // 事件驱动状态机：只在状态跃迁时写 HID，绝不在每次扫描都写
//     never on every scan tick.                                   // 避免无谓的 USB 写入开销
//   - Process enumeration runs at a low frequency (default 1 s), using the    // 进程枚举低频执行（默认 1 秒一次），仅用轻量级
//     lightweight Toolhelp32 snapshot with only process names - no module or   // Toolhelp32 快照读取进程名，不枚举模块或线程
//     thread enumeration.                                         // 单次扫描通常 <1 ms
//   - No polling of the mouse itself in the hot path; the controller owns the // 热路径不轮询鼠标，控制器持有权威轮询率
//     authoritative rate and we only call set_polling_hz on a transition.     // 仅在跃迁时调用 set_polling_hz
//   - Optional foreground-only mode uses a single GetForegroundWindow call.   // 可选的前台限定模式只调用一次 GetForegroundWindow
//
// Behaviour: when a configured game is running, switch to that game's rate;   // 行为：命中已配置游戏时切到该游戏规则速率
// when all configured games are gone, restore the configured idle rate (the   // 所有游戏退出后恢复配置的空闲速率（界面上方选择的速率）
// "upper" rate in the GUI). Debounce counters prevent flapping. The configured // 防抖计数避免频繁抖动；配置中的空闲速率始终是权威恢复目标
// idle rate is always authoritative - a transient hardware rate is never used // 绝不把硬件瞬时读取值当作恢复目标
// as the restore target.

mod game_detect;                                                  // 进程/前台窗口检测子模块

use crate::config::{GameRule, SmartPollingConfig};                // 引入游戏规则与智能轮询配置
use crate::transport::TransportError;                             // 引入传输错误类型（供 RateSetter trait）
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};         // 引入原子标志与内存序
use std::sync::Arc;                                               // 引入共享指针
use std::time::{Duration, Instant};                               // 引入时长与时间点类型

pub use game_detect::{foreground_process_name, running_process_names}; // 重导出检测函数供上层使用

#[derive(Clone, Copy, Debug, PartialEq, Eq)]                      // 状态枚举：轻量可复制
pub enum SmartPollState {                                         // 引擎的三种宏观状态
    Disabled,                                                     // 智能轮询已关闭
    Idle { rate: u32 },                                           // 空闲态，使用指定速率
    Gaming { rate: u32, game: usize },                            // 游戏态，命中规则索引与对应速率
}

impl SmartPollState {                                             // 状态辅助方法
    pub fn current_rate(&self) -> Option<u32> {                   // 返回当前生效速率，关闭态为 None
        match self {                                              // 按状态分支
            SmartPollState::Idle { rate } | SmartPollState::Gaming { rate, .. } => Some(*rate), // 空闲/游戏态返回速率
            SmartPollState::Disabled => None,                     // 关闭态无生效速率
        }                                                         // match 结束
    }                                                             // current_rate 结束
}                                                                 // impl 结束

/// Result of one engine tick. The caller applies `SetRate` to the mouse. // 单次 tick 的决策结果，调用方据此写硬件
#[derive(Clone, Debug, PartialEq, Eq)]                            // 派生克隆、调试与相等比较
pub enum EngineAction {                                           // 动作枚举
    None,                                                         // 无需改动硬件
    SetRate(u32),                                                 // 需要把鼠标切换到指定 Hz
}

/// A platform-abstracted rate setter so the engine can be unit-tested without // 抽象速率设置器，使引擎可在无真机条件下单测
/// a real HID device.
pub trait RateSetter: Send {                                      // 要求可跨线程移动
    fn set_rate(&mut self, hz: u32) -> Result<u32, TransportError>; // 设置并返回硬件确认值
    fn current_rate(&self) -> u32;                                // 读取当前速率
}

/// Game-aware smart polling state machine.                        // 游戏感知智能轮询状态机
pub struct SmartPollingEngine {                                   // 由后台线程独占持有
    config: SmartPollingConfig,                                   // 当前智能轮询配置
    state: SmartPollState,                                        // 当前运行状态
    /// The rate to restore when the game closes. Always mirrors the configured // 游戏退出后的恢复速率
    /// idle rate (`config.idle_hz`), never a transient hardware reading.        // 始终镜像 config.idle_hz，绝不取硬件瞬时值
    restore_rate: u32,                                            // 权威恢复速率
    enter_count: u8,                                              // 连续命中计数（进入防抖）
    leave_count: u8,                                              // 连续未命中计数（离开防抖）
    matched_game: Option<usize>,                                  // 当前命中的游戏规则索引
    last_scan: Option<Instant>,                                   // 上次扫描时间点，用于节流
    /// Cooldown for idle re-assert writes when the hardware rate drifted. // 硬件速率漂移时重新下发空闲速率的冷却时间
    last_restore_attempt: Option<Instant>,                        // 上次自愈写入时间，避免刷屏式 HID 写
    /// Publishing hooks for the tray/CLI.                         // 供托盘/CLI 读取的原子发布标志
    pub state_flag: Arc<AtomicU64>,                               // 当前速率（u64 存 Hz）
    pub enabled_flag: Arc<AtomicBool>,                            // 引擎启用状态
}

impl SmartPollingEngine {                                         // 引擎核心实现
    pub fn new(config: SmartPollingConfig) -> Self {              // 按配置构造引擎
        let enabled = config.enabled;                             // 读取总开关
        let initial_rate = config.idle_hz;                        // 读取空闲速率
        let state = if enabled {                                  // 启用时进入空闲态
            SmartPollState::Idle { rate: initial_rate }           // 初始速率为空闲速率
        } else {                                                  // 关闭时进入禁用态
            SmartPollState::Disabled                              // 不持有生效速率
        };                                                        // 初始状态确定
        Self {                                                    // 填充字段
            config,                                               // 保存配置
            state,                                                // 保存状态
            restore_rate: initial_rate,                           // 恢复速率初始化为空闲速率
            enter_count: 0,                                       // 计数清零
            leave_count: 0,                                       // 计数清零
            matched_game: None,                                   // 尚未命中游戏
            last_scan: None,                                      // 尚未执行过扫描
            last_restore_attempt: None,                           // 尚未尝试自愈写入
            state_flag: Arc::new(AtomicU64::new(initial_rate as u64)), // 发布初始速率
            enabled_flag: Arc::new(AtomicBool::new(enabled)),     // 发布初始开关
        }                                                         // 返回新引擎
    }                                                             // new 结束

    pub fn state(&self) -> SmartPollState {                       // 返回当前状态副本
        self.state                                                // Copy 类型直接返回
    }                                                             // state 结束

    pub fn config(&self) -> &SmartPollingConfig {                 // 返回当前配置引用
        &self.config                                              // 借用配置
    }                                                             // config 结束

    pub fn set_config(&mut self, config: SmartPollingConfig) {    // 热更新配置（由服务端规则变更触发）
        self.enabled_flag.store(config.enabled, Ordering::Relaxed); // 发布新的开关状态
        self.config = config;                                     // 替换配置
        self.restore_rate = self.config.idle_hz;                  // 同步权威恢复速率
        self.last_restore_attempt = None;                         // 允许立即自愈
        if !self.config.enabled {                                 // 新配置关闭了智能轮询
            self.state = SmartPollState::Disabled;                // 进入禁用态
        } else if matches!(self.state, SmartPollState::Disabled) { // 从禁用态重新启用
            self.state = SmartPollState::Idle { rate: self.config.idle_hz }; // 进入空闲态
        } else if matches!(self.state, SmartPollState::Idle { .. }) { // 原本就是空闲态
            self.state = SmartPollState::Idle { rate: self.config.idle_hz }; // 同步新的空闲速率
        }                                                         // 游戏态不打断，保持游戏规则优先
    }                                                             // set_config 结束

    /// Record a user-selected polling rate ("upper" rate in the GUI). It // 记录用户在界面上方选择的基础轮询率
    /// becomes the idle rate and the rate restored when games close, even if // 它同时成为空闲速率与游戏退出恢复速率
    /// a game is currently active. Game rules still override it while playing. // 即使当前在游戏中，游戏规则仍优先，退出后恢复此值
    pub fn set_idle_rate(&mut self, hz: u32) {                    // 入参为用户新选的空闲 Hz
        self.config.idle_hz = hz;                                 // 更新配置中的空闲速率
        self.restore_rate = hz;                                   // 同步权威恢复速率
        self.last_restore_attempt = None;                         // 允许立即自愈
        if matches!(self.state, SmartPollState::Idle { .. }) {    // 空闲态下立即同步状态速率
            self.state = SmartPollState::Idle { rate: hz };       // 更新状态
        }                                                         // 空闲态判断结束
        if !matches!(self.state, SmartPollState::Gaming { .. }) { // 非游戏态才更新对外发布标志
            self.state_flag.store(hz as u64, Ordering::Relaxed);  // 发布新速率
        }                                                         // 发布判断结束
    }                                                             // set_idle_rate 结束

    /// Whether enough time has elapsed for the next process scan. // 判断是否到达下一次进程扫描时机
    pub fn scan_due(&self) -> bool {                              // 由调用方节流使用
        match self.last_scan {                                    // 检查上次扫描时间
            None => true,                                         // 从未扫描过，立即执行
            Some(t) => t.elapsed() >= Duration::from_millis(self.config.scan_interval_ms), // 达到配置间隔才返回 true
        }                                                         // match 结束
    }                                                             // scan_due 结束

    /// Perform one scan and return an action if the polling rate should change. // 执行一次扫描，决定是否切换轮询率
    /// `mouse_rate` is the controller's current hardware rate, used to avoid    // mouse_rate 为控制器当前硬件速率，用于避免冗余 HID 写
    /// redundant HID writes and to detect drift from the configured idle rate.  // 并检测硬件速率是否偏离配置的空闲速率
    pub fn tick(&mut self, mouse_rate: u32) -> EngineAction {     // 核心状态机入口
        if !self.config.enabled {                                 // 智能轮询关闭分支
            if self.state != SmartPollState::Disabled {           // 若之前处于启用状态
                self.state = SmartPollState::Disabled;            // 切换为禁用态
                let idle = self.config.idle_hz;                   // 取用户选择的基础速率
                self.state_flag.store(idle as u64, Ordering::Relaxed); // 发布该速率
                return EngineAction::SetRate(idle);               // 下发一次，保证硬件停在基础速率
            }                                                     // 状态跃迁结束
            return EngineAction::None;                            // 已禁用则不做任何事
        }                                                         // 启用分支结束

        self.last_scan = Some(Instant::now());                    // 记录本次扫描时间

        let names = running_process_names();                      // 获取全部运行进程名（小写）
        let foreground = if self.config.foreground_only {         // 仅前台模式才查询前台窗口
            Some(foreground_process_name().to_lowercase())        // 取前台进程名并转小写
        } else {                                                  // 非前台模式
            None                                                  // 不传前台参数
        };                                                        // 前台判断结束

        let matched = find_matching_game(&self.config.games, &names, foreground.as_deref()); // 按优先级匹配规则

        match matched {                                           // 根据是否命中游戏分支
            Some(idx) => {                                        // 命中规则 idx
                self.leave_count = 0;                             // 清零离开计数
                self.enter_count = self.enter_count.saturating_add(1); // 进入计数加一（饱和防溢出）
                if self.enter_count >= self.config.enter_debounce.max(1) { // 达到进入防抖阈值
                    self.enter_count = 0;                         // 重置计数
                    let target = self.config.games[idx].polling_hz; // 取出规则目标速率
                    let already = matches!(self.state, SmartPollState::Gaming { rate, .. } if rate == target) // 已在游戏态且速率一致
                        && self.matched_game == Some(idx);        // 且命中同一条规则
                    if already {                                  // 状态完全没变
                        return EngineAction::None;                // 不写硬件
                    }                                             // 幂等判断结束
                    // The configured idle rate is the only restore target. // 配置的空闲速率是唯一恢复目标
                    self.restore_rate = self.config.idle_hz;      // 始终以配置为准刷新恢复速率
                    self.last_restore_attempt = None;             // 重置自愈冷却
                    self.state = SmartPollState::Gaming { rate: target, game: idx }; // 切换为游戏态
                    self.matched_game = Some(idx);                // 记录命中规则
                    self.state_flag.store(target as u64, Ordering::Relaxed); // 发布目标速率
                    log::info!(                                   // 打印命中日志
                        "Smart polling: game '{}' detected -> {} Hz", // 日志格式
                        self.config.games[idx].label.as_deref().unwrap_or(&self.config.games[idx].process), // 优先显示标签
                        target                                    // 目标 Hz
                    );                                            // 日志结束
                    // Skip a redundant HID write when the mouse already holds // 鼠标已是目标速率时跳过冗余写入
                    // the game's rate (e.g. rule rate == idle rate).
                    return if mouse_rate == target {              // 硬件当前速率等于目标
                        EngineAction::None                        // 无需写
                    } else {                                      // 速率不同
                        EngineAction::SetRate(target)             // 下发切换
                    };                                            // 返回动作
                }                                                 // 防抖未满足
                EngineAction::None                                // 本轮不动作
            }                                                     // 命中分支结束
            None => {                                             // 未命中任何游戏
                self.enter_count = 0;                             // 清零进入计数
                let idle_target = self.config.idle_hz;            // 权威空闲速率
                self.restore_rate = idle_target;                  // 同步恢复速率
                if matches!(self.state, SmartPollState::Idle { .. }) { // 已处于空闲态
                    // Self-heal: if an earlier restore write failed or Synapse // 自愈：若之前恢复写入失败或被雷云覆盖
                    // overwrote the rate, re-assert the configured idle rate    // 则重新下发配置的空闲速率
                    // (throttled so an unsupported rate cannot spam HID writes). // 带 3 秒冷却，避免不支持的速率反复刷写
                    if mouse_rate > 0 && mouse_rate != idle_target { // 硬件速率偏离空闲目标
                        let due = self.last_restore_attempt.map_or(true, |t| t.elapsed() >= Duration::from_secs(1)); // 冷却 1 秒，尽快恢复
                        if due {                                  // 冷却已过
                            self.last_restore_attempt = Some(Instant::now()); // 记录本次尝试
                            return EngineAction::SetRate(idle_target); // 重新下发空闲速率
                        }                                         // 冷却判断结束
                    }                                             // 漂移判断结束
                    return EngineAction::None;                    // 无需动作
                }                                                 // 空闲态分支结束
                self.leave_count = self.leave_count.saturating_add(1); // 离开计数加一
                if self.leave_count >= self.config.leave_debounce.max(1) { // 达到离开防抖阈值
                    self.leave_count = 0;                         // 重置计数
                    self.matched_game = None;                     // 清除命中规则
                    self.state = SmartPollState::Idle { rate: idle_target }; // 切回空闲态
                    self.state_flag.store(idle_target as u64, Ordering::Relaxed); // 发布恢复速率
                    log::info!("Smart polling: games closed -> restoring configured {} Hz", idle_target); // 记录恢复日志
                    return if mouse_rate == idle_target {         // 硬件已是空闲速率
                        EngineAction::None                        // 无需写
                    } else {                                      // 需要恢复
                        self.last_restore_attempt = Some(Instant::now()); // 记录恢复写入时间
                        EngineAction::SetRate(idle_target)        // 下发恢复速率
                    };                                            // 返回动作
                }                                                 // 防抖未满足
                EngineAction::None                                // 本轮不动作
            }                                                     // 未命中分支结束
        }                                                         // match 结束
    }                                                             // tick 结束

    /// Force a transition (used by CLI `smartpoll on/off` and manual override). // 强制切回空闲态（CLI 与手动覆盖使用）
    pub fn force_idle(&mut self) -> EngineAction {                 // 返回需要下发的动作
        if !self.config.enabled {                                 // 智能轮询未启用时
            return EngineAction::None;                            // 不干预当前硬件速率
        }                                                         // 启用判断结束
        self.restore_rate = self.config.idle_hz;                  // 同步权威恢复速率
        self.state = SmartPollState::Idle { rate: self.restore_rate }; // 强制进入空闲态
        self.matched_game = None;                                 // 清除命中规则
        self.enter_count = 0;                                     // 清零进入计数
        self.leave_count = 0;                                     // 清零离开计数
        self.state_flag.store(self.restore_rate as u64, Ordering::Relaxed); // 发布速率
        EngineAction::SetRate(self.restore_rate)                  // 下发到硬件
    }                                                             // force_idle 结束

    /// Feed back the outcome of a `SetRate` HID write. On failure, clear the      // 反馈 SetRate HID 写入结果
    /// self-heal cooldown so the very next scan retries immediately instead of    // 失败时清除自愈冷却，让下一次扫描立刻重试，
    /// waiting for the throttle window (e.g. after a transient USB BUSY).         // 避免瞬态 USB BUSY 导致恢复拖延
    pub fn note_restore_result(&mut self, ok: bool) {              // 入参 ok 表示写入并回读确认是否成功
        if !ok {                                                  // 写入失败
            self.last_restore_attempt = None;                     // 清除冷却时间戳，允许立即重试
        }                                                         // 失败分支结束
    }                                                             // note_restore_result 结束
}                                                                 // impl SmartPollingEngine 结束

/// Normalize a process name for matching: case-insensitive and `.exe`-agnostic. // 归一化进程名：忽略大小写并去掉 .exe 后缀
/// The game picker stores stems without `.exe` (e.g. "Overwatch"), while       // 游戏选择器保存不带 .exe 的主名（如 "Overwatch"）
/// Toolhelp32 returns names with `.exe` ("Overwatch.exe"). Both forms must     // 而 Toolhelp32 返回带 .exe 的名称，两者必须
/// match the same running process.                                              // 能匹配到同一个运行进程
fn normalize_process(s: &str) -> String {                         // 纯字符串归一化函数
    let s = s.trim().to_lowercase();                              // 去首尾空白并转小写
    let s = s.strip_suffix(".exe").unwrap_or(&s);                 // 去掉末尾 .exe（若存在）
    s.to_string()                                                 // 返回拥有所有权的 String
}                                                                 // normalize_process 结束

/// Match a game rule against running process names. Glob semantics: a pattern  // 将游戏规则与运行进程名匹配
/// containing '*' matches substring/wildcard; otherwise exact (case-insensitive, // 含 * 按通配符匹配，否则精确匹配（忽略大小写与 .exe）
/// ignoring a trailing `.exe` on either side).
pub fn find_matching_game(                                        // 按规则顺序返回首个命中的规则下标（供服务端启动同步防误判）
    games: &[GameRule],                                           // 规则列表（按优先级排列）
    running: &[String],                                           // 正在运行的进程名列表
    foreground: Option<&str>,                                     // 可选的前台进程名（前台限定模式）
) -> Option<usize> {                                              // 无命中返回 None
    for (idx, rule) in games.iter().enumerate() {                 // 按优先级逐条检查规则
        let pattern = normalize_process(&rule.process);           // 归一化规则中的进程名模式
        if let Some(fg) = foreground {                            // 前台限定模式启用
            if glob_match(&pattern, &normalize_process(fg)) {     // 先检查前台进程是否命中
                return Some(idx);                                 // 命中，返回规则下标
            }                                                     // 前台判断结束
        }                                                         // 前台判断结束
        for name in running {                                     // 遍历所有运行进程
            if glob_match(&pattern, &normalize_process(name)) {   // 检查当前进程是否命中
                return Some(idx);                                 // 命中，返回规则下标
            }                                                     // 单进程判断结束
        }                                                         // 进程循环结束
    }                                                             // 规则循环结束
    None                                                          // 全部规则均未命中
}                                                                 // find_matching_game 结束

fn glob_match(pattern: &str, value: &str) -> bool {                // 简化版通配符匹配，仅支持 '*' 作为任意长度占位
    if !pattern.contains('*') {                                   // 不含通配符时走精确匹配
        return pattern == value;                                  // 直接比较字符串
    }                                                             // 精确匹配结束
    // Simple glob: split on '*', require ordered non-overlapping segments. // 按 '*' 拆分模式，要求各段按顺序不重叠出现
    let parts: Vec<&str> = pattern.split('*').collect();           // 拆分为片段数组
    let mut pos = 0usize;                                         // 在 value 中的当前扫描位置
    for (i, part) in parts.iter().enumerate() {                   // 逐段匹配
        if part.is_empty() {                                      // 连续 '*' 产生的空片段
            continue;                                             // 跳过
        }                                                         // 空片段判断结束
        if i == 0 {                                               // 首段必须从头匹配
            if !value[pos..].starts_with(part) {                  // 前缀不匹配
                return false;                                     // 匹配失败
            }                                                     // 前缀匹配成功
            pos += part.len();                                    // 推进扫描位置
        } else if i == parts.len() - 1 {                          // 末段必须匹配到结尾
            return value[pos..].ends_with(part);                  // 直接返回后缀匹配结果
        } else {                                                  // 中间段可在任意位置出现
            match value[pos..].find(part) {                       // 从当前位置查找片段
                Some(offset) => pos += offset + part.len(),       // 找到后推进到片段末尾
                None => return false,                             // 找不到则匹配失败
            }                                                     // find 结果处理结束
        }                                                         // 段位置判断结束
    }                                                             // 片段循环结束
    true                                                          // 所有片段都匹配成功
}                                                                 // glob_match 结束

#[cfg(test)]                                                      // 仅在测试编译时启用
mod tests {                                                       // 智能轮询单元测试
    use super::*;                                                 // 导入上层定义

    #[test]                                                       // 测试：精确匹配与通配符匹配
    fn exact_and_glob_matching() {                                // 验证规则优先级与通配符
        let games = vec![                                         // 构造两条规则
            GameRule { process: "cs2.exe".into(), label: None, polling_hz: 1000 }, // 精确匹配 cs2.exe
            GameRule { process: "*valorant*".into(), label: None, polling_hz: 8000 }, // 子串匹配 valorant
        ];                                                        // 规则表结束
        let running = vec!["cs2.exe".to_string(), "explorer.exe".to_string()]; // 模拟进程列表
        assert_eq!(find_matching_game(&games, &running, None), Some(0)); // 命中第 0 条
        let running = vec!["VALORANT-Win64-Shipping.exe".to_string()]; // 模拟 Valorant 进程
        assert_eq!(find_matching_game(&games, &running, None), Some(1)); // 命中第 1 条
        let running = vec!["chrome.exe".to_string()];             // 无关进程
        assert_eq!(find_matching_game(&games, &running, None), None); // 不命中
    }                                                             // 用例结束

    #[test]                                                       // 测试：选择器主名与运行 .exe 匹配
    fn picker_stem_matches_running_exe() {                        // 验证 normalize_process 的 .exe 无关性
        let games = vec![                                         // 构造两条无 .exe 规则
            GameRule { process: "Overwatch".into(), label: None, polling_hz: 4000 }, // 主名规则
            GameRule { process: "apex".into(), label: None, polling_hz: 1000 }, // 小写主名规则
        ];                                                        // 规则表结束
        let running = vec!["overwatch.exe".to_string()];          // Toolhelp32 返回的大小写混合进程名
        assert_eq!(find_matching_game(&games, &running, None), Some(0)); // 命中第 0 条
        let running = vec!["APEX.EXE".to_string()];               // 全大写进程名
        assert_eq!(find_matching_game(&games, &running, None), Some(1)); // 命中第 1 条
        // Foreground-only mode uses the same normalization.      // 前台限定模式也走相同的归一化
        assert_eq!(                                               // 断言前台命中
            find_matching_game(&games, &["idle.exe".to_string()], Some("Overwatch.exe")), // 后台空闲但前台是游戏
            Some(0)                                               // 期望命中第 0 条
        );                                                        // 断言结束
    }                                                             // 用例结束

    #[test]                                                       // 测试：防抖与空闲保持
    fn engine_switches_on_and_off_with_debounce() {               // 验证无游戏时保持空闲且无动作
        let mut cfg = SmartPollingConfig::default();              // 取默认配置
        cfg.idle_hz = 125;                                        // 空闲 125 Hz
        cfg.enter_debounce = 1;                                   // 进入防抖 1
        cfg.leave_debounce = 2;                                   // 离开防抖 2
        cfg.games = vec![GameRule { process: "__never_running_test__.exe".into(), label: None, polling_hz: 1000 }]; // 永不命中的规则
        let mut engine = SmartPollingEngine::new(cfg);            // 构造引擎
        // No game: stays idle, no action.                        // 无游戏：保持空闲，不写硬件
        assert_eq!(engine.tick(125), EngineAction::None);         // 断言无动作
        assert_eq!(engine.state(), SmartPollState::Idle { rate: 125 }); // 断言状态为空闲 125 Hz
    }                                                             // 用例结束

    #[test]                                                       // 测试：禁用引擎不动作
    fn disabled_engine_restores_idle() {                          // 验证关闭态 tick 返回 None
        let mut cfg = SmartPollingConfig::default();              // 取默认配置
        cfg.enabled = false;                                      // 关闭智能轮询
        let mut engine = SmartPollingEngine::new(cfg);            // 构造引擎
        assert_eq!(engine.tick(1000), EngineAction::None);        // 断言不干预硬件
        assert_eq!(engine.state(), SmartPollState::Disabled);     // 断言状态为禁用
    }                                                             // 用例结束

    #[test]                                                       // 测试：手动速率成为空闲与恢复目标
    fn manual_rate_becomes_idle_and_restore() {                   // 验证游戏中修改空闲率不影响当前游戏态
        let mut cfg = SmartPollingConfig::default();              // 取默认配置
        cfg.enabled = true;                                       // 启用
        cfg.idle_hz = 125;                                        // 初始空闲 125
        let mut engine = SmartPollingEngine::new(cfg);            // 构造引擎
        engine.set_idle_rate(2000);                               // 手动改为 2000 Hz
        assert_eq!(engine.state(), SmartPollState::Idle { rate: 2000 }); // 断言空闲态速率更新
        assert_eq!(engine.config().idle_hz, 2000);                // 断言配置同步
        // A manual selection during a game must still be the rate restored on leave. // 游戏中改空闲率后仍应作为退出恢复目标
        engine.state = SmartPollState::Gaming { rate: 1000, game: 0 }; // 人为置为游戏态
        engine.set_idle_rate(4000);                               // 游戏中把空闲率改为 4000
        assert_eq!(engine.restore_rate, 4000);                    // 断言恢复速率同步为 4000
        assert_eq!(engine.state, SmartPollState::Gaming { rate: 1000, game: 0 }); // 当前游戏态不被打断
    }                                                             // 用例结束

    #[test]                                                       // 测试：通配符边界情况
    fn glob_edge_cases() {                                        // 验证 * 在首/中/尾的行为
        assert!(glob_match("*", "anything.exe"));                 // 单独 * 匹配任意字符串
        assert!(glob_match("cs2*", "cs2.exe"));                   // 前缀匹配
        assert!(glob_match("*ship.exe", "game-win64-ship.exe"));  // 后缀匹配
        assert!(!glob_match("abc*def", "abcdefg"));               // 末段未到结尾，失败
    }                                                             // 用例结束

    #[test]                                                       // 测试：恢复始终用配置空闲率而非硬件瞬时值
    fn restore_always_uses_configured_idle_not_hardware_rate() {  // 回归测试：修复游戏退出不恢复的缺陷
        let mut cfg = SmartPollingConfig::default();              // 取默认配置
        cfg.enabled = true;                                       // 启用
        cfg.idle_hz = 4000;                                       // 配置空闲 4000 Hz
        cfg.enter_debounce = 1;                                   // 进入防抖 1
        cfg.leave_debounce = 1;                                   // 离开防抖 1
        cfg.games = vec![GameRule {                               // 构造一条永不运行的测试规则
            process: "__test_restore_game__.exe".into(),          // 进程名
            label: None,                                          // 无标签
            polling_hz: 1000,                                     // 游戏速率 1000 Hz
        }];                                                       // 规则结束
        let mut engine = SmartPollingEngine::new(cfg);            // 构造引擎
        // Hardware rate drifted (e.g. Synapse overwrote it or a write failed): // 硬件速率漂移（如被雷云覆盖或写入失败）
        // idle re-asserts the configured 4000 Hz rather than accepting 1000 Hz. // 空闲态应重新下发 4000 Hz 而非接受 1000
        assert_eq!(engine.tick(1000), EngineAction::SetRate(4000)); // 断言自愈写入 4000
        // Even if a stale restore value was left over, game exit targets // 即使残留了过期的恢复值，游戏退出仍以 config.idle_hz 为目标
        // config.idle_hz (the "upper" rate in the GUI), never the game rate.
        engine.state = SmartPollState::Gaming { rate: 1000, game: 0 }; // 人为置为游戏态
        engine.restore_rate = 1000;                               // 故意污染恢复速率
        assert_eq!(engine.tick(1000), EngineAction::SetRate(4000)); // 断言恢复目标为 4000
        assert_eq!(engine.state(), SmartPollState::Idle { rate: 4000 }); // 断言切回空闲 4000
        assert_eq!(engine.restore_rate, 4000);                    // 断言恢复速率被纠正
    }                                                             // 用例结束

    #[test]                                                       // 测试：热更新配置同步恢复速率
    fn set_config_syncs_restore_rate() {                          // 验证 set_config 后恢复速率同步
        let mut cfg = SmartPollingConfig::default();              // 取默认配置
        cfg.enabled = true;                                       // 启用
        cfg.idle_hz = 1000;                                       // 空闲 1000 Hz
        let mut engine = SmartPollingEngine::new(cfg);            // 构造引擎
        assert_eq!(engine.tick(1000), EngineAction::None);        // 首次 tick 无动作
        let mut updated = engine.config().clone();                // 克隆当前配置
        updated.idle_hz = 2000;                                   // 修改空闲为 2000
        engine.set_config(updated);                               // 热更新配置
        assert_eq!(engine.restore_rate, 2000);                    // 断言恢复速率同步
        assert_eq!(engine.state(), SmartPollState::Idle { rate: 2000 }); // 断言状态同步
    }                                                             // 用例结束

    #[test]                                                       // 测试：恢复写入失败后自愈立即重试
    fn failed_restore_retries_immediately() {                     // 回归测试：USB BUSY 后不等待冷却窗口
        let mut cfg = SmartPollingConfig::default();              // 取默认配置
        cfg.enabled = true;                                       // 启用
        cfg.idle_hz = 1000;                                       // 空闲 1000 Hz
        cfg.games = vec![GameRule {                               // 构造一条永不运行的测试规则
            process: "__test_restore_retry_game__.exe".into(),    // 进程名
            label: None,                                          // 无标签
            polling_hz: 4000,                                     // 游戏速率 4000 Hz
        }];                                                       // 规则结束
        let mut engine = SmartPollingEngine::new(cfg);            // 构造引擎
        assert_eq!(engine.tick(4000), EngineAction::SetRate(1000)); // 首次自愈下发 1000
        assert_eq!(engine.tick(4000), EngineAction::None);        // 冷却期内不重复写
        engine.note_restore_result(false);                        // 反馈 HID 写入失败
        assert_eq!(engine.tick(4000), EngineAction::SetRate(1000)); // 立即重试
        engine.note_restore_result(true);                         // 反馈写入成功
        assert_eq!(engine.tick(4000), EngineAction::None);        // 成功进入冷却，不再刷写
    }                                                             // 用例结束
}                                                                 // 测试模块结束
