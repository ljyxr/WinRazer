// SPDX-License-Identifier: GPL-2.0-or-later
// Native Windows HID transport (windows crate 0.58 API). Uses Win32 SetupAPI +
// hid.dll via pure-Rust bindings - no external C library / driver / k-ext.
//
// Windows equivalent of MacRazer's IOKit HIDDevice.swift:
//   - enumerate HID interfaces under the Razer vendor id (no device grab)
//   - pick the control interface that answers a 90-byte feature report
//   - SetFeature(request) -> 31 ms -> GetFeature(response), retry on BUSY

use super::{send_with_retry, RazerTransport, TransportError, DEFAULT_ATTEMPTS, RECEIVER_WAIT};
use crate::protocol::{commands::Commands, devices, RazerReport, RazerStatus};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature, HidD_GetPreparsedData,
    HidD_SetFeature, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE, OPEN_EXISTING,
};

/// GUID_DEVINTERFACE_HID
const GUID_DEVINTERFACE_HID: GUID = GUID::from_u128(0x4D1E55B2_F16F_11CF_88CB_001111000030);
const GENERIC_READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;
const SHARE_READ_WRITE: FILE_SHARE_MODE = FILE_SHARE_MODE(1 | 2);

/// HANDLE wrapper that is safe to move to the smart-poll daemon thread.
/// A HID handle is a single-owner OS object; we only ever have one thread using it.
#[repr(transparent)]
struct SendHandle(HANDLE);
unsafe impl Send for SendHandle {}

#[derive(Clone, Debug)]
pub struct DiscoveredDevice {
    pub path: OsString,
    pub vid: u16,
    pub pid: u16,
}

/// Enumerate all HID interfaces matching a vendor id, without grabbing the
/// device. Mirrors MacRazer's `matchingDevices(vendorId:)`.
pub fn discover(vendor_id: u16) -> Result<Vec<DiscoveredDevice>, TransportError> {
    let info = unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVINTERFACE_HID),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }
    .map_err(|e| TransportError::Io(format!("SetupDiGetClassDevsW: {e}")))?;

    let mut found = Vec::new();
    let mut index: u32 = 0;
    loop {
        let mut interface_data = SP_DEVICE_INTERFACE_DATA {
            cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if unsafe {
            SetupDiEnumDeviceInterfaces(
                info,
                None,
                &GUID_DEVINTERFACE_HID,
                index,
                &mut interface_data,
            )
        }
        .is_err()
        {
            break; // ERROR_NO_MORE_ITEMS or other: end enumeration
        }
        index += 1;

        let mut required: u32 = 0;
        unsafe {
            let _ = SetupDiGetDeviceInterfaceDetailW(
                info,
                &interface_data,
                None,
                0,
                Some(&mut required),
                None,
            );
        }
        if required == 0 {
            continue;
        }
        let mut buffer = vec![0u8; required as usize];
        let detail_ptr = buffer.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        unsafe {
            (*detail_ptr).cbSize = if std::mem::size_of::<usize>() == 8 { 8 } else { 5 };
            if SetupDiGetDeviceInterfaceDetailW(
                info,
                &interface_data,
                Some(detail_ptr),
                required,
                None,
                None,
            )
            .is_err()
            {
                continue;
            }
        }

        let path_wide = unsafe { (*detail_ptr).DevicePath.as_ptr() };
        let path_len = unsafe {
            let mut n = 0usize;
            while *path_wide.add(n) != 0 {
                n += 1;
            }
            n
        };
        let path = OsString::from_wide(unsafe { std::slice::from_raw_parts(path_wide, path_len) });

        // Open query-only to read attributes (does not grab the device).
        let wide_path: Vec<u16> = path.encode_wide().chain(std::iter::once(0)).collect();
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide_path.as_ptr()),
                0,
                SHARE_READ_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                HANDLE::default(),
            )
        };
        let handle = match handle {
            Ok(h) => h,
            Err(_) => continue,
        };
        let mut attrs = HIDD_ATTRIBUTES::default();
        attrs.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
        let ok = unsafe { HidD_GetAttributes(handle, &mut attrs) };
        unsafe {
            let _ = CloseHandle(handle);
        }
        if !ok.as_bool() || attrs.VendorID != vendor_id {
            continue;
        }
        found.push(DiscoveredDevice {
            path,
            vid: attrs.VendorID,
            pid: attrs.ProductID,
        });
    }
    unsafe {
        let _ = SetupDiDestroyDeviceInfoList(info);
    }
    Ok(found)
}

/// A live connection to one HID control interface.
pub struct WindowsHidDevice {
    handle: SendHandle,
    pid: u16,
    name: String,
    /// Some control interfaces need HID report id 0x00 prepended to the 90B
    /// report. Tried both variants when opening.
    prefix_report_id: bool,
}

impl WindowsHidDevice {
    pub fn open(device: &DiscoveredDevice) -> Result<Self, TransportError> {
        Self::open_ex(device, false)
    }
    pub fn open_with_prefix(device: &DiscoveredDevice) -> Result<Self, TransportError> {
        Self::open_ex(device, true)
    }

    fn open_ex(device: &DiscoveredDevice, prefix_report_id: bool) -> Result<Self, TransportError> {
        let wide: Vec<u16> = device.path.encode_wide().chain(std::iter::once(0)).collect();
        // HidD_{Get,Set}Feature do not require GENERIC_READ/WRITE access. A
        // handle opened with dwDesiredAccess=0 is enough, and — crucially —
        // succeeds even while Razer Synapse holds the device exclusively.
        // Try full access first, then fall back to the query-only handle.
        let mut handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ_WRITE,
                SHARE_READ_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                HANDLE::default(),
            )
        };
        if handle.is_err() {
            handle = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    0,
                    SHARE_READ_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    HANDLE::default(),
                )
            };
        }
        let handle = handle.map_err(|e| {
            TransportError::Io(format!(
                "CreateFileW failed: {e} (last error {:?})",
                unsafe { GetLastError() }
            ))
        })?;
        Ok(Self {
            handle: SendHandle(handle),
            pid: device.pid,
            name: devices::profile_for_pid(device.pid).name.to_string(),
            prefix_report_id,
        })
    }

    fn exchange_once(&mut self, report: RazerReport) -> Result<RazerReport, TransportError> {
        let mut wire = report.serialized().to_vec();
        if self.prefix_report_id {
            wire.insert(0, 0x00); // HID report id 0
        }
        let ok = unsafe {
            HidD_SetFeature(
                self.handle.0,
                wire.as_ptr() as *const core::ffi::c_void,
                wire.len() as u32,
            )
        };
        if !ok.as_bool() {
            return Err(TransportError::Io(format!(
                "HidD_SetFeature failed: {:?}",
                unsafe { GetLastError() }
            )));
        }
        std::thread::sleep(RECEIVER_WAIT);

        let mut buf = vec![0u8; wire.len()];
        let mut busy_retries = 0;
        loop {
            let ok = unsafe {
                HidD_GetFeature(
                    self.handle.0,
                    buf.as_mut_ptr() as *mut core::ffi::c_void,
                    buf.len() as u32,
                )
            };
            if !ok.as_bool() {
                return Err(TransportError::Io(format!(
                    "HidD_GetFeature failed: {:?}",
                    unsafe { GetLastError() }
                )));
            }
            let payload = if self.prefix_report_id { &buf[1..] } else { &buf[..] };
            let (parsed, crc_ok) =
                RazerReport::parse(payload).ok_or(TransportError::BadResponse)?;
            if !crc_ok {
                log::warn!("CRC mismatch on response (class={:#04x} id={:#04x})", payload[6], payload[7]);
            }
            log::debug!(
                "reply status={:#04x} class={:#04x} id={:#04x} args={:02x?} crc_ok={} (req class={:#04x} id={:#04x})",
                parsed.status, parsed.command_class, parsed.command_id,
                &parsed.arguments[..8], crc_ok, report.command_class, report.command_id
            );
            if parsed.status == RazerStatus::Busy as u8 && busy_retries < 4 {
                busy_retries += 1;
                std::thread::sleep(RECEIVER_WAIT * busy_retries as u32);
                continue;
            }
            return match RazerStatus::try_from(parsed.status).ok() {
                Some(RazerStatus::Successful) | Some(RazerStatus::New) => Ok(parsed),
                Some(RazerStatus::Busy) => Err(TransportError::Timeout),
                Some(RazerStatus::NotSupported) => Err(TransportError::NotSupported),
                Some(RazerStatus::Failure) => Err(TransportError::CommandFailed),
                _ => Err(TransportError::Timeout),
            };
        }
    }
}

impl RazerTransport for WindowsHidDevice {
    fn product_id(&self) -> u16 {
        self.pid
    }
    fn product_name(&self) -> String {
        self.name.clone()
    }
    fn send(&mut self, mut report: RazerReport) -> Result<RazerReport, TransportError> {
        report.transaction_id = devices::transaction_id(self.pid);
        self.exchange_once(report)
    }
}

/// Read the HID feature-report length advertised by a collection. The Razer
/// control protocol uses a 90-byte report (or 91 with report-id 0 prepended);
/// other collections (keyboard, consumer, etc.) use other lengths and reject
/// our report with ERROR_INVALID_FUNCTION.
pub fn feature_report_len(device: &DiscoveredDevice) -> Option<u16> {
    let wide: Vec<u16> = device.path.encode_wide().chain(std::iter::once(0)).collect();
    // Preparsed data requires at least GENERIC_READ. Fall back to 0-access.
    let mut handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            0x8000_0000, // GENERIC_READ
            SHARE_READ_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            HANDLE::default(),
        )
    };
    if handle.is_err() {
        handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                SHARE_READ_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                HANDLE::default(),
            )
        };
    }
    let handle = handle.ok()?;
    let mut preparsed = PHIDP_PREPARSED_DATA::default();
    let ok = unsafe { HidD_GetPreparsedData(handle, &mut preparsed) };
    let result = if ok.as_bool() {
        let mut caps = HIDP_CAPS::default();
        let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
        if status.0 == 0 {
            Some(caps.FeatureReportByteLength)
        } else {
            None
        }
    } else {
        None
    };
    unsafe {
        if ok.as_bool() {
            let _ = HidD_FreePreparsedData(preparsed);
        }
        let _ = CloseHandle(handle);
    }
    result
}

/// Dump per-collection capabilities for diagnostics.
pub fn probe(vendor_id: u16) -> Result<(), TransportError> {
    let devs = discover(vendor_id)?;
    if devs.is_empty() {
        return Err(TransportError::NotFound);
    }
    for (i, d) in devs.iter().enumerate() {
        let wide: Vec<u16> = d.path.encode_wide().chain(std::iter::once(0)).collect();
        // Try each access level and report where it fails.
        for (label, access) in [
            ("RW ", GENERIC_READ_WRITE),
            ("R  ", 0x8000_0000u32),
            ("Q  ", 0u32),
        ] {
            let h = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    access,
                    SHARE_READ_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    HANDLE::default(),
                )
            };
            match h {
                Ok(handle) => {
                    let mut preparsed = PHIDP_PREPARSED_DATA::default();
                    let gp = unsafe { HidD_GetPreparsedData(handle, &mut preparsed) };
                    let caps_len = if gp.as_bool() {
                        let mut caps = HIDP_CAPS::default();
                        let st = unsafe { HidP_GetCaps(preparsed, &mut caps) };
                        unsafe { let _ = HidD_FreePreparsedData(preparsed); }
                        if st.0 == 0 { format!("{}", caps.FeatureReportByteLength) } else { format!("caps_err({:#x})", st.0) }
                    } else {
                        format!("prep_err({:?})", unsafe { GetLastError() })
                    };
                    // Try raw get-feature at both candidate sizes.
                    let mut gf_res = String::new();
                    for n in [90u32, 91u32] {
                        let mut buf = vec![0u8; n as usize];
                        let gf = unsafe {
                            HidD_GetFeature(
                                handle,
                                buf.as_mut_ptr() as *mut core::ffi::c_void,
                                n,
                            )
                        };
                        gf_res.push_str(&format!(
                            "get{n}={} ",
                            if gf.as_bool() { "ok".into() }
                            else { format!("err({:?})", unsafe { GetLastError() }) }
                        ));
                    }
                    // Try raw set-feature with a plausible 90-byte request,
                    // both with and without a leading report-id byte.
                    let mut sf_res = String::new();
                    for n in [90u32, 91u32] {
                        let mut buf = vec![0u8; n as usize];
                        buf[0] = 0x00; // report id
                        let sf = unsafe {
                            HidD_SetFeature(
                                handle,
                                buf.as_mut_ptr() as *mut core::ffi::c_void,
                                n,
                            )
                        };
                        sf_res.push_str(&format!(
                            "set{n}={} ",
                            if sf.as_bool() { "ok".into() }
                            else { format!("err({:?})", unsafe { GetLastError() }) }
                        ));
                    }
                    // If this collection accepted a 91-byte feature report,
                    // run a batch of real command exchanges and dump replies.
                    let mut exch_lines: Vec<String> = Vec::new();
                    if sf_res.contains("set91=ok") {
                        let commands: Vec<(&str, RazerReport)> = vec![
                            ("poll ", Commands::get_polling_rate()),
                            ("poll2", Commands::get_polling_rate2()),
                            ("fw   ", Commands::get_firmware_version()),
                            ("serial", Commands::get_serial()),
                            ("batt ", Commands::get_battery_level()),
                            ("dpi86", {
                                let mut r = RazerReport::new(0x04, 0x86, 0x26);
                                r.arguments[0] = 0x01;
                                r
                            }),
                            ("dpi85", {
                                let mut r = RazerReport::new(0x04, 0x85, 0x07);
                                r.arguments[0] = 0x01;
                                r
                            }),
                            ("dpi81", RazerReport::new(0x04, 0x81, 0x03)),
                            ("dpi01", RazerReport::new(0x04, 0x01, 0x2A)),
                        ];
                        for (name, report) in commands {
                            let mut report = report;
                            report.transaction_id = devices::transaction_id(d.pid);
                            let mut wire = report.serialized().to_vec();
                            wire.insert(0, 0x00); // report id prefix -> 91 bytes
                            let sf = unsafe {
                                HidD_SetFeature(
                                    handle,
                                    wire.as_ptr() as *const core::ffi::c_void,
                                    wire.len() as u32,
                                )
                            };
                            if !sf.as_bool() {
                                exch_lines.push(format!("{name}: setfeature err({:?})", unsafe { GetLastError() }));
                                continue;
                            }
                            std::thread::sleep(RECEIVER_WAIT);
                            let mut buf = vec![0u8; 91];
                            let gf = unsafe {
                                HidD_GetFeature(
                                    handle,
                                    buf.as_mut_ptr() as *mut core::ffi::c_void,
                                    buf.len() as u32,
                                )
                            };
                            if !gf.as_bool() {
                                exch_lines.push(format!("{name}: getfeature err({:?})", unsafe { GetLastError() }));
                                continue;
                            }
                            let payload = &buf[1..];
                            if let Some((parsed, crc_ok)) = RazerReport::parse(payload) {
                                exch_lines.push(format!(
                                    "{name}: status={:#04x} class={:#04x} id={:#04x} args={:02x?} crc_ok={}",
                                    parsed.status, parsed.command_class, parsed.command_id,
                                    &parsed.arguments[..8], crc_ok
                                ));
                            } else {
                                exch_lines.push(format!("{name}: parse failed"));
                            }
                        }
                    }
                    unsafe { let _ = CloseHandle(handle); }
                    println!(
                        "  [{i:02}] {label} open=OK  caps={caps_len}  {gf_res} {sf_res} pid={:#06x}",
                        d.pid
                    );
                    for line in &exch_lines {
                        println!("        {line}");
                    }
                }
                Err(_) => {
                    println!(
                        "  [{i:02}] {label} open=ERR({:?})",
                        unsafe { GetLastError() }
                    );
                }
            }
        }
    }
    Ok(())
}

/// Open the best control interface for a Razer mouse: prefer registry-known
/// PIDs, then the one that successfully answers a polling-rate read.
pub fn open_best(vendor_id: u16) -> Result<WindowsHidDevice, TransportError> {
    let mut devs = discover(vendor_id)?;
    if devs.is_empty() {
        return Err(TransportError::NotFound);
    }
    // Collections advertising a 90/91-byte feature report are the Razer
    // control interface; probe them before anything else.
    devs.sort_by_key(|d| {
        let len = feature_report_len(d).unwrap_or(0);
        let is_control = len == 90 || len == 91;
        (
            !is_control,
            !devices::registry().contains_key(&d.pid),
            d.pid,
        )
    });

    let mut last_error = TransportError::NotFound;
    for dev in devs {
        for prefix in [false, true] {
            // A collection may be grabbed exclusively by Synapse. That is not
            // fatal: keep trying the remaining collections instead of bailing.
            let mut handle = if prefix {
                match WindowsHidDevice::open_with_prefix(&dev) {
                    Ok(h) => h,
                    Err(e) => {
                        log::debug!("open (prefix={prefix}) {:?} failed: {e}", dev.path);
                        last_error = e;
                        continue;
                    }
                }
            } else {
                match WindowsHidDevice::open(&dev) {
                    Ok(h) => h,
                    Err(e) => {
                        log::debug!("open (prefix={prefix}) {:?} failed: {e}", dev.path);
                        last_error = e;
                        continue;
                    }
                }
            };
            // Probe with a universally-supported read (firmware version).
            // Polling-rate is not: newer mice return NotSupported for the
            // classic command, which must not disqualify a valid interface.
            match send_with_retry(&mut handle, Commands::get_firmware_version(), DEFAULT_ATTEMPTS) {
                Ok(_) => return Ok(handle),
                Err(e) => last_error = e,
            }
        }
    }
    Err(last_error)
}

impl Drop for WindowsHidDevice {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle.0);
        }
    }
}
