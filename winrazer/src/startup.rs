// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Windows startup registration (HKCU Run) with a hidden VBS launcher so the // 通过 HKCU Run 注册表实现开机自启，配合隐藏 VBS 启动器
// background daemon starts without flashing a console window. // 使后台守护进程启动时不会闪出黑色控制台窗口

use std::io;                                                      // 引入标准 IO 错误类型
use windows::core::PCWSTR;                                        // 引入宽字符串指针类型（Win32 W 系列 API 要求）
use windows::Win32::System::Registry::{                           // 引入注册表操作 API
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW, // 打开/读写/删除键值与关闭句柄
    HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, // 注册表句柄、根键、权限、类型常量
    RRF_RT_REG_SZ,                                                // 读取过滤标志：仅接受 REG_SZ 字符串值
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run"; // 当前用户自启项注册表路径
const RUN_VALUE: &str = "WinRazer";                               // 自启项名称，便于用户识别与删除
const VBS_NAME: &str = "winrazer-bg.vbs";                         // 隐藏启动脚本文件名，与 config.json 同目录

fn wide(s: &str) -> Vec<u16> {                                    // 将 Rust UTF-8 字符串转为 Win32 需要的 UTF-16 空结尾数组
    s.encode_utf16().chain(std::iter::once(0)).collect()          // 编码为 UTF-16 单元并追加结尾 0
}                                                                 // wide 结束

fn io_err(e: windows::core::Error) -> io::Error {                  // 将 windows crate 错误包装成标准 io::Error
    io::Error::new(io::ErrorKind::Other, e)                       // 使用 Other 种类保留原始错误信息
}                                                                 // io_err 结束

fn open_run_key() -> io::Result<HKEY> {                           // 打开（必要时创建）HKCU\...\Run 键
    let sub = wide(RUN_SUBKEY);                                   // 把子键路径转为宽字符串
    let mut hkey = HKEY::default();                               // 准备接收打开的注册表句柄
    unsafe {                                                      // Win32 注册表调用需要 unsafe
        RegCreateKeyExW(                                          // 创建或打开指定注册表键
            HKEY_CURRENT_USER,                                    // 根键：当前用户，无需管理员权限
            PCWSTR(sub.as_ptr()),                                 // 子键路径指针
            0,                                                    // 保留参数，必须为 0
            None,                                                 // 键类名，通常为 null
            REG_OPTION_NON_VOLATILE,                              // 非易失：重启后仍保留
            KEY_ALL_ACCESS,                                       // 申请读写权限
            None,                                                 // 安全描述符，使用默认
            &mut hkey,                                            // 输出：打开的句柄
            None,                                                 // 不关心是新建还是已存在
        )                                                         // 调用结束
        .ok()                                                     // 将 Windows HRESULT/错误码转为 Result
        .map_err(io_err)?;                                        // 失败时转换为 io::Error 并提前返回
    }                                                             // unsafe 结束
    Ok(hkey)                                                      // 返回可用句柄（调用方负责关闭）
}                                                                 // open_run_key 结束

fn launcher_vbs_path() -> io::Result<std::path::PathBuf> {        // 计算隐藏启动脚本的落盘路径
    let dir = crate::config::Config::path();                      // 取得 config.json 的完整文件路径（注意不是目录）
    let parent = dir                                              // 在其上取父目录
        .parent()                                                 // 返回 %APPDATA%\WinRazer
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "config parent directory missing"))?; // 无父目录时报错
    Ok(parent.join(VBS_NAME))                                     // 拼接 winrazer-bg.vbs 路径
}                                                                 // launcher_vbs_path 结束

/// Check whether the WinRazer startup entry exists in HKCU Run.   // 检查开机自启项是否已注册
pub fn is_run_at_startup() -> io::Result<bool> {                  // 返回 true 表示已启用自启
    let name = wide(RUN_VALUE);                                   // 值名转为宽字符串
    let hkey = open_run_key()?;                                   // 打开 Run 键，失败则向上传播
    let mut buf = vec![0u16; 1024];                               // 1024 个 UTF-16 单元缓冲区，足够容纳路径
    let mut size_bytes = (buf.len() * 2) as u32;                  // 以字节为单位的缓冲区大小（每单元 2 字节）
    let mut kind = REG_VALUE_TYPE::default();                     // 接收实际值类型
    let ok = unsafe {                                             // 调用 RegGetValueW 读取键值
        RegGetValueW(                                             // 读取指定值
            hkey,                                                 // 已打开的 Run 键句柄
            None,                                                 // 子键为空，直接读当前键
            PCWSTR(name.as_ptr()),                                // 值名 "WinRazer"
            RRF_RT_REG_SZ,                                        // 只接受 REG_SZ 类型
            Some(&mut kind as *mut REG_VALUE_TYPE),               // 输出实际类型（供调试）
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),      // 输出数据缓冲区
            Some(&mut size_bytes),                                // 输入输出：缓冲区字节数
        )                                                         // 调用结束
        .ok()                                                     // 转为 Result
        .is_ok()                                                  // 只关心是否成功，不关心内容
    };                                                            // unsafe 结束
    unsafe { let _ = RegCloseKey(hkey); }                         // 关闭注册表句柄，避免泄漏
    Ok(ok)                                                        // 返回键值是否存在
}                                                                 // is_run_at_startup 结束

/// Enable or disable launching WinRazer at Windows logon.         // 启用或禁用 Windows 登录时自启
///
/// When enabled, writes a hidden VBS launcher next to config.json and points // 启用时：在 config.json 旁写隐藏 VBS 启动器
/// the HKCU Run value at it with `--tray --no-browser`, so the server starts // 并让 Run 值以 --tray --no-browser 调用它，从而静默启动
/// silently with only a taskbar tray icon and no console or browser window. // 仅显示任务栏托盘图标，无控制台和浏览器窗口
pub fn set_run_at_startup(enabled: bool) -> io::Result<()> {      // enabled=true 注册自启，false 移除自启
    let name = wide(RUN_VALUE);                                   // 值名转宽字符串
    let hkey = open_run_key()?;                                   // 打开 Run 键
    let result: io::Result<()> = if enabled {                     // 根据开关分支，结果统一保存在 result
        let exe = std::env::current_exe()?;                       // 获取当前可执行文件绝对路径
        let vbs_path = launcher_vbs_path()?;                      // 获取 VBS 脚本目标路径
        if let Some(parent) = vbs_path.parent() {                 // 若父目录存在
            std::fs::create_dir_all(parent)?;                     // 确保 %APPDATA%\WinRazer 存在
        }                                                         // 目录确保结束
        let quoted_cmd = format!("\"{}\" --tray --no-browser", exe.display()); // 拼出带引号的启动命令与后台参数
        let escaped = quoted_cmd.replace('"', "\"\"");            // VBS 字符串内双引号需转义为两个双引号
        let vbs = format!(                                        // 生成两行 VBScript：创建 WScript.Shell 并静默运行
            "Set sh = CreateObject(\"WScript.Shell\")\r\nsh.Run \"{}\", 0, False\r\n", // 窗口样式 0=隐藏，False=不等待
            escaped                                               // 填入转义后的启动命令
        );                                                        // 脚本内容构造结束
        std::fs::write(&vbs_path, vbs)?;                          // 写入 VBS 文件

        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()); // 读取系统目录，默认 C:\Windows
        let host = std::path::Path::new(&windir).join("System32").join("wscript.exe"); // 定位 wscript.exe 宿主
        let command = format!("\"{}\" \"{}\"", host.display(), vbs_path.display()); // 组成 Run 键的启动命令行
        let bytes: Vec<u8> = wide(&command).iter().flat_map(|u| u.to_le_bytes()).collect(); // 将 UTF-16 单元展开为小端字节流
        unsafe {                                                  // 调用 RegSetValueExW 写入 REG_SZ
            RegSetValueExW(                                       // 设置注册表值
                hkey,                                             // Run 键句柄
                PCWSTR(name.as_ptr()),                            // 值名 "WinRazer"
                0,                                                // 保留参数，必须为 0
                REG_SZ,                                           // 字符串类型
                Some(&bytes),                                     // UTF-16LE 字节数据（含结尾 0）
            )                                                     // 调用结束
            .ok()                                                 // 转为 Result
            .map_err(io_err)                                      // 转换为 io::Error
        }                                                         // unsafe 结束
    } else {                                                      // 关闭自启分支
        let status = unsafe { RegDeleteValueW(hkey, PCWSTR(name.as_ptr())) }; // 删除 Run 键下的 WinRazer 值
        // ERROR_FILE_NOT_FOUND is fine: the entry was already absent. // 错误码 2 表示本来就不存在，视为成功
        let res = if status.0 == 2 { Ok(()) } else { status.ok().map_err(io_err) }; // 容忍不存在，其他错误上报
        if let Ok(vbs) = launcher_vbs_path() {                    // 若能得到脚本路径
            let _ = std::fs::remove_file(vbs);                    // 顺手清理 VBS 启动器，忽略清理失败
        }                                                         // 清理结束
        res                                                       // 返回删除注册表值的结果
    };                                                            // 分支结束
    unsafe { let _ = RegCloseKey(hkey); }                         // 关闭注册表句柄
    result                                                        // 返回操作结果
}                                                                 // set_run_at_startup 结束
