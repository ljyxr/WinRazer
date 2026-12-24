// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Lightweight Windows process/game detection (windows crate 0.58 API). // 轻量级 Windows 进程/游戏检测（windows crate 0.58 API）
//
// Uses CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS) and reads only szExeFile // 使用 CreateToolhelp32Snapshot 快照并仅读取 szExeFile 字段
// for each process - one snapshot syscall plus a linear walk. Typically <1 ms // 一次快照系统调用 + 线性遍历，数百个进程通常耗时 <1 ms
// for a few hundred processes. Called at most once per scan_interval (1 s). // 最多每 scan_interval（默认 1 秒）调用一次，开销可忽略

use windows::Win32::Foundation::CloseHandle;                      // 引入内核对象句柄关闭函数
use windows::Win32::System::Diagnostics::ToolHelp::{               // 引入 ToolHelp 进程快照 API
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, // 快照创建与遍历函数、进程条目结构
    TH32CS_SNAPPROCESS,                                           // 快照标志：仅采集进程列表
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId}; // 引入前台窗口查询 API

/// Return the executable names (lower-cased) of all running processes. // 返回所有运行中进程的可执行文件名（全小写）
pub fn running_process_names() -> Vec<String> {                   // 用于与游戏规则中的进程名做匹配
    let mut names = Vec::new();                                   // 收集进程名的动态数组
    let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } { // 创建系统进程快照，第二个参数 0 表示当前系统
        Ok(h) => h,                                               // 成功获得快照句柄
        Err(e) => {                                               // 快照失败时记录日志并返回空列表
            log::warn!("CreateToolhelp32Snapshot failed: {e}");   // 输出警告便于诊断权限问题
            return names;                                         // 返回空列表，不影响主流程
        }                                                         // 错误处理结束
    };                                                            // 快照句柄获取结束

    let mut entry = PROCESSENTRY32W {                             // 初始化进程条目结构体
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,    // 必须填写结构体大小，否则 API 拒绝遍历
        ..Default::default()                                      // 其余字段清零
    };                                                            // 结构体构造结束
    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok() { // 获取第一个进程条目
        loop {                                                    // 线性遍历所有进程
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(260); // 查找 UTF-16 字符串结尾的 0，最多 260 字符
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]); // 将 UTF-16 文件名转为 Rust String（非法序列替换而非报错）
            if !name.is_empty() {                                 // 跳过空名称
                names.push(name.to_lowercase());                  // 统一转小写，方便后续忽略大小写匹配
            }                                                     // 空名判断结束
            if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() { // 尝试获取下一个进程，失败表示遍历结束
                break;                                            // 退出循环
            }                                                     // 遍历判断结束
        }                                                         // 循环结束
    }                                                             // 首条目判断结束
    unsafe {                                                      // 释放内核快照句柄
        let _ = CloseHandle(snapshot);                            // 忽略关闭错误，避免句柄泄漏
    }                                                             // unsafe 结束
    names                                                         // 返回进程名列表
}                                                                 // running_process_names 结束

/// Return the executable name of the process owning the foreground window. // 返回当前前台窗口所属进程的可执行文件名
pub fn foreground_process_name() -> String {                      // 用于判断游戏是否处于前台焦点
    let hwnd = unsafe { GetForegroundWindow() };                  // 获取当前前台窗口句柄
    if hwnd.0.is_null() {                                         // 无前台窗口（如锁屏或桌面未激活）
        return String::new();                                     // 返回空字符串
    }                                                             // 空句柄判断结束
    let mut pid = 0u32;                                           // 存放前台窗口所属进程 ID
    unsafe {                                                      // 调用 Win32 API 查询 PID
        GetWindowThreadProcessId(hwnd, Some(&mut pid));           // 第二个参数接收进程 ID
    }                                                             // unsafe 结束
    if pid == 0 || pid == u32::MAX {                              // 0 或 -1 表示无效 PID
        return String::new();                                     // 返回空字符串
    }                                                             // PID 校验结束
    let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } { // 创建进程快照以反查 PID 对应名称
        Ok(h) => h,                                               // 成功获得句柄
        Err(_) => return String::new(),                           // 失败则返回空字符串
    };                                                            // 快照获取结束
    let mut entry = PROCESSENTRY32W {                             // 初始化遍历条目
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,    // 填写结构体大小
        ..Default::default()                                      // 其余字段清零
    };                                                            // 结构体构造结束
    let mut result = String::new();                               // 存放匹配到的进程名
    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok() { // 遍历首个进程
        loop {                                                    // 逐个比对 PID
            if entry.th32ProcessID == pid {                       // 找到目标进程
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(260); // 计算 UTF-16 名称长度
                result = String::from_utf16_lossy(&entry.szExeFile[..len]); // 转换为 Rust 字符串
                break;                                            // 找到后立即退出遍历
            }                                                     // PID 匹配结束
            if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() { // 无更多进程
                break;                                            // 退出循环
            }                                                     // 遍历判断结束
        }                                                         // 循环结束
    }                                                             // 首条目判断结束
    unsafe {                                                      // 释放快照句柄
        let _ = CloseHandle(snapshot);                            // 忽略关闭结果
    }                                                             // unsafe 结束
    result                                                        // 返回前台进程名（未找到为空串）
}                                                                 // foreground_process_name 结束
