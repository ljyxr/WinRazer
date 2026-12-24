// SPDX-License-Identifier: GPL-2.0-or-later
// Windows startup registration (HKCU Run) with a hidden VBS launcher so the
// background daemon starts without flashing a console window.

use std::io;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
    RRF_RT_REG_SZ,
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "WinRazer";
const VBS_NAME: &str = "winrazer-bg.vbs";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn io_err(e: windows::core::Error) -> io::Error {
    io::Error::new(io::ErrorKind::Other, e)
}

fn open_run_key() -> io::Result<HKEY> {
    let sub = wide(RUN_SUBKEY);
    let mut hkey = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_ALL_ACCESS,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(io_err)?;
    }
    Ok(hkey)
}

fn launcher_vbs_path() -> io::Result<std::path::PathBuf> {
    let dir = crate::config::Config::path();
    let parent = dir
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "config parent directory missing"))?;
    Ok(parent.join(VBS_NAME))
}

/// Check whether the WinRazer startup entry exists in HKCU Run.
pub fn is_run_at_startup() -> io::Result<bool> {
    let name = wide(RUN_VALUE);
    let hkey = open_run_key()?;
    let mut buf = vec![0u16; 1024];
    let mut size_bytes = (buf.len() * 2) as u32;
    let mut kind = REG_VALUE_TYPE::default();
    let ok = unsafe {
        RegGetValueW(
            hkey,
            None,
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            Some(&mut kind as *mut REG_VALUE_TYPE),
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            Some(&mut size_bytes),
        )
        .ok()
        .is_ok()
    };
    unsafe { let _ = RegCloseKey(hkey); }
    Ok(ok)
}

/// Enable or disable launching WinRazer at Windows logon.
///
/// When enabled, writes a hidden VBS launcher next to config.json and points
/// the HKCU Run value at it with `--tray --no-browser`, so the server starts
/// silently with only a taskbar tray icon and no console or browser window.
pub fn set_run_at_startup(enabled: bool) -> io::Result<()> {
    let name = wide(RUN_VALUE);
    let hkey = open_run_key()?;
    let result: io::Result<()> = if enabled {
        let exe = std::env::current_exe()?;
        let vbs_path = launcher_vbs_path()?;
        if let Some(parent) = vbs_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let quoted_cmd = format!("\"{}\" --tray --no-browser", exe.display());
        let escaped = quoted_cmd.replace('"', "\"\"");
        let vbs = format!(
            "Set sh = CreateObject(\"WScript.Shell\")\r\nsh.Run \"{}\", 0, False\r\n",
            escaped
        );
        std::fs::write(&vbs_path, vbs)?;

        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let host = std::path::Path::new(&windir).join("System32").join("wscript.exe");
        let command = format!("\"{}\" \"{}\"", host.display(), vbs_path.display());
        let bytes: Vec<u8> = wide(&command).iter().flat_map(|u| u.to_le_bytes()).collect();
        unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR(name.as_ptr()),
                0,
                REG_SZ,
                Some(&bytes),
            )
            .ok()
            .map_err(io_err)
        }
    } else {
        let status = unsafe { RegDeleteValueW(hkey, PCWSTR(name.as_ptr())) };
        // ERROR_FILE_NOT_FOUND is fine: the entry was already absent.
        let res = if status.0 == 2 { Ok(()) } else { status.ok().map_err(io_err) };
        if let Ok(vbs) = launcher_vbs_path() {
            let _ = std::fs::remove_file(vbs);
        }
        res
    };
    unsafe { let _ = RegCloseKey(hkey); }
    result
}
