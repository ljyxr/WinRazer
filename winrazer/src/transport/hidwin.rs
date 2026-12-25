// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Native Windows HID transport (windows crate 0.58 API). Uses Win32 SetupAPI + // 原生 Windows HID 传输（windows crate 0.58 API）：纯 Rust 绑定 SetupAPI
// hid.dll via pure-Rust bindings - no external C library / driver / k-ext.     // 与 hid.dll，无需外部 C 库、驱动或内核扩展
//
// Windows equivalent of MacRazer's IOKit HIDDevice.swift:          // 对应 MacRazer 的 IOKit HIDDevice.swift
//   - enumerate HID interfaces under the Razer vendor id (no device grab) // 按雷蛇 VID 枚举 HID 接口（不独占设备）
//   - pick the control interface that answers a 90-byte feature report    // 挑选能响应 90 字节 Feature Report 的控制接口
//   - SetFeature(request) -> 31 ms -> GetFeature(response), retry on BUSY  // SetFeature 请求 → 等待 31 ms → GetFeature 响应，BUSY 时重试

use super::{send_with_retry, RazerTransport, TransportError, DEFAULT_ATTEMPTS, RECEIVER_WAIT}; // 引入传输抽象与重试常量
use crate::protocol::{commands::Commands, devices, RazerReport, RazerStatus}; // 引入命令、设备表、报文与状态码
use std::ffi::OsString;                                           // 引入 Windows 宽路径字符串类型
use std::os::windows::ffi::{OsStrExt, OsStringExt};               // 引入 UTF-16 宽字符编码/解码扩展
use windows::core::{GUID, PCWSTR};                                // 引入 GUID 与宽字符串指针
use windows::Win32::Devices::DeviceAndDriverInstallation::{       // 引入 SetupAPI 设备枚举 API
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, // 销毁/枚举/获取设备信息集
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, // 获取接口详情、仅枚举已插入设备接口
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, // 接口数据与详情结构体
};
use windows::Win32::Devices::HumanInterfaceDevice::{               // 引入 hid.dll 函数
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature, HidD_GetPreparsedData, // 释放预解析数据/取属性/读写 Feature
    HidD_GetProductString, HidD_SetFeature, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS, // 读产品字符串/写 Feature/取能力/对应结构体
    PHIDP_PREPARSED_DATA,                                          // HID 预解析数据指针类型
};
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE}; // 引入句柄关闭与错误码函数
use windows::Win32::Storage::FileSystem::{                        // 引入文件打开 API
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE, OPEN_EXISTING, // 宽字符创建文件、访问权限、共享模式、打开已存在
};

/// GUID_DEVINTERFACE_HID                                          // HID 设备接口类 GUID
const GUID_DEVINTERFACE_HID: GUID = GUID::from_u128(0x4D1E55B2_F16F_11CF_88CB_001111000030); // Windows 标准 HID 接口 GUID
const GENERIC_READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;        // GENERIC_READ | GENERIC_WRITE 访问掩码
const SHARE_READ_WRITE: FILE_SHARE_MODE = FILE_SHARE_MODE(1 | 2);  // FILE_SHARE_READ | FILE_SHARE_WRITE，允许与雷云共存

/// HANDLE wrapper that is safe to move to the smart-poll daemon thread. // 可安全移动到智能轮询后台线程的句柄包装
/// A HID handle is a single-owner OS object; we only ever have one thread using it. // HID 句柄为单所有者对象，本程序保证仅一个线程使用
#[repr(transparent)]                                              // 内存布局与内部 HANDLE 完全一致，零开销包装
struct SendHandle(HANDLE);                                        // 包装 Win32 HANDLE
unsafe impl Send for SendHandle {}                                // 显式声明可跨线程移动（由单线程独占约束保证安全）

#[derive(Clone, Debug)]                                           // 派生克隆与调试输出
pub struct DiscoveredDevice {                                     // 枚举到的单个 HID 接口
    pub path: OsString,                                           // 设备接口路径（CreateFileW 使用）
    pub vid: u16,                                                 // USB 厂商 ID
    pub pid: u16,                                                 // USB 产品 ID
    pub product: String,                                          // 硬件 iProduct 自报的产品名（可能为空或泛化名）
}

/// Read the USB iProduct string reported by the HID device itself. // 读取 HID 设备自身上报的 USB iProduct 产品字符串
/// This is authoritative even for PIDs absent from our registry.   // 即使 PID 不在内置表中，它也是型号名称的权威来源
fn hid_product_string(handle: HANDLE) -> String {                  // 从已打开的查询句柄读取产品名
    let mut buf = [0u8; 512];                                      // 256 个 UTF-16 字符的接收缓冲区
    if !unsafe { HidD_GetProductString(handle, buf.as_mut_ptr() as *mut core::ffi::c_void, buf.len() as u32) }.as_bool() { // 调用 hid.dll 查询
        return String::new();                                     // 查询失败返回空串
    }                                                             // 查询判断结束
    let units: Vec<u16> = buf.chunks_exact(2)                      // 按 UTF-16 码元切分字节流
        .map(|c| u16::from_le_bytes([c[0], c[1]]))                // 小端还原为宽字符
        .take_while(|&u| u != 0)                                  // 截断到结尾 NUL
        .collect();                                               // 收集宽字符数组
    String::from_utf16_lossy(&units).trim().to_string()           // 解码为 UTF-8 并去除首尾空白
}

/// Windows sometimes reports a generic class string instead of the // Windows 有时对复合 USB 设备的 HID 接口只上报泛化类别名
/// marketing model name on composite interfaces; reject those.     // 而非真实型号名，因此需要识别并过滤这些泛化名
fn is_generic_product_name(name: &str) -> bool {                   // 判断产品名是否缺乏型号信息
    let l = name.to_ascii_lowercase();                            // 转小写做不区分大小写的匹配
    name.is_empty()                                               // 空串无效
        || l.contains("hid-compliant")                            // "HID-compliant mouse" 等系统泛化名
        || l.contains("usb input device")                         // 英文 USB 输入设备
        || l.contains("usb 输入设备")                              // 中文 USB 输入设备
        || l.contains("符合 hid 标准")                            // 中文 HID 标准设备
        || l.contains("system controller")                        // 系统控制器
        || l.contains("consumer control")                         // 消费者控制设备
}

/// Enumerate all HID interfaces matching a vendor id, without grabbing the // 按 VID 枚举所有 HID 接口且不独占设备
/// device. Mirrors MacRazer's `matchingDevices(vendorId:)`.        // 对应 MacRazer 的 matchingDevices(vendorId:)
pub fn discover(vendor_id: u16) -> Result<Vec<DiscoveredDevice>, TransportError> { // 返回匹配 VID 的接口列表
    let info = unsafe {                                           // 调用 SetupAPI 获取设备信息集
        SetupDiGetClassDevsW(                                     // 获取指定设备接口类的信息集句柄
            Some(&GUID_DEVINTERFACE_HID),                         // 过滤为 HID 接口类
            PCWSTR::null(),                                       // 不限制设备实例 ID
            None,                                                 // 不关联特定窗口
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,                // 仅当前已连接设备 + 按接口枚举
        )                                                         // 调用结束
    }                                                             // unsafe 结束
    .map_err(|e| TransportError::Io(format!("SetupDiGetClassDevsW: {e}")))?; // 失败转换为 IO 错误

    let mut found = Vec::new();                                   // 收集符合条件的设备
    let mut index: u32 = 0;                                       // 接口枚举下标
    loop {                                                        // 逐个枚举接口
        let mut interface_data = SP_DEVICE_INTERFACE_DATA {       // 初始化接口数据结构体
            cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, // 必须填写结构体字节数
            ..Default::default()                                  // 其余字段清零
        };                                                        // 结构体构造结束
        if unsafe {                                               // 调用枚举函数
            SetupDiEnumDeviceInterfaces(                          // 按下标获取接口数据
                info,                                             // 设备信息集句柄
                None,                                             // 不限制设备信息元素
                &GUID_DEVINTERFACE_HID,                           // 接口类 GUID
                index,                                            // 当前下标
                &mut interface_data,                              // 输出接口数据
            )                                                     // 调用结束
        }                                                         // unsafe 结束
        .is_err()                                                 // 失败（多为 ERROR_NO_MORE_ITEMS）
        {
            break; // ERROR_NO_MORE_ITEMS or other: end enumeration // 枚举结束
        }                                                         // 失败判断结束
        index += 1;                                               // 推进下标

        let mut required: u32 = 0;                                // 接收详情所需字节数
        unsafe {                                                  // 第一次调用仅查询长度
            let _ = SetupDiGetDeviceInterfaceDetailW(              // 传入空缓冲区以取得 required
                info,                                             // 信息集句柄
                &interface_data,                                  // 当前接口
                None,                                             // 不提供输出缓冲区
                0,                                                // 缓冲区大小 0
                Some(&mut required),                              // 输出所需字节数
                None,                                             // 不需要额外信息
            );                                                    // 调用结束
        }                                                         // unsafe 结束
        if required == 0 {                                        // 无法获取长度
            continue;                                             // 跳过该接口
        }                                                         // 长度判断结束
        let mut buffer = vec![0u8; required as usize];            // 按所需长度分配原始字节缓冲区
        let detail_ptr = buffer.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W; // 转为详情结构体指针
        unsafe {                                                  // 填写 cbSize 并第二次调用取详情
            (*detail_ptr).cbSize = if std::mem::size_of::<usize>() == 8 { 8 } else { 5 }; // 64 位为 8，32 位为 5
            if SetupDiGetDeviceInterfaceDetailW(                  // 正式获取接口详情
                info,                                             // 信息集句柄
                &interface_data,                                  // 当前接口
                Some(detail_ptr),                                 // 输出缓冲区
                required,                                         // 缓冲区大小
                None,                                             // 不需要长度输出
                None,                                             // 不需要额外信息
            )                                                     // 调用结束
            .is_err()                                             // 失败
            {
                continue;                                         // 跳过该接口
            }                                                     // 失败判断结束
        }                                                         // unsafe 结束

        let path_wide = unsafe { (*detail_ptr).DevicePath.as_ptr() }; // 取得以 0 结尾的 UTF-16 设备路径指针
        let path_len = unsafe {                                   // 手动计算 UTF-16 长度
            let mut n = 0usize;                                   // 计数器
            while *path_wide.add(n) != 0 {                        // 直到遇到结尾 0
                n += 1;                                           // 计数加一
            }                                                     // 循环结束
            n                                                     // 返回长度（不含结尾 0）
        };                                                        // unsafe 结束
        let path = OsString::from_wide(unsafe { std::slice::from_raw_parts(path_wide, path_len) }); // 构造 OsString 路径

        // Open query-only to read attributes (does not grab the device). // 以零访问权限打开，仅读属性，不独占设备
        let wide_path: Vec<u16> = path.encode_wide().chain(std::iter::once(0)).collect(); // 转为 UTF-16 空结尾数组
        let handle = unsafe {                                     // 调用 CreateFileW
            CreateFileW(                                          // 打开设备接口
                PCWSTR(wide_path.as_ptr()),                       // 设备路径
                0,                                                // dwDesiredAccess=0：仅查询，不与雷云冲突
                SHARE_READ_WRITE,                                 // 允许读写共享
                None,                                             // 默认安全属性
                OPEN_EXISTING,                                    // 必须已存在
                FILE_FLAGS_AND_ATTRIBUTES(0),                     // 无特殊标志
                HANDLE::default(),                                // 无模板句柄
            )                                                     // 调用结束
        };                                                        // unsafe 结束
        let handle = match handle {                               // 检查打开结果
            Ok(h) => h,                                           // 成功
            Err(_) => continue,                                   // 失败则跳过该接口
        };                                                        // 结果判断结束
        let mut attrs = HIDD_ATTRIBUTES::default();               // 准备接收 HID 属性
        attrs.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32; // 填写结构体大小
        let ok = unsafe { HidD_GetAttributes(handle, &mut attrs) }; // 查询 VID/PID/版本
        let product = if ok.as_bool() && attrs.VendorID == vendor_id { // 确认为目标 VID 时再读产品名
            hid_product_string(handle)                            // 读取硬件自报的 iProduct 字符串
        } else {                                                  // 否则不读
            String::new()                                         // 留空
        };                                                        // 产品名获取结束
        unsafe {                                                  // 立即关闭查询句柄
            let _ = CloseHandle(handle);                          // 避免句柄泄漏
        }                                                         // unsafe 结束
        if !ok.as_bool() || attrs.VendorID != vendor_id {         // 查询失败或 VID 不匹配
            continue;                                             // 跳过
        }                                                         // VID 判断结束
        found.push(DiscoveredDevice {                             // 加入结果列表
            path,                                                 // 设备路径
            vid: attrs.VendorID,                                  // VID
            pid: attrs.ProductID,                                 // PID
            product,                                              // 硬件上报名（供显示与图片匹配）
        });                                                       // 插入结束
    }                                                             // 枚举循环结束
    unsafe {                                                      // 释放设备信息集
        let _ = SetupDiDestroyDeviceInfoList(info);               // 销毁 SetupAPI 信息集句柄
    }                                                             // unsafe 结束
    Ok(found)                                                     // 返回所有匹配接口
}                                                                 // discover 结束

/// A live connection to one HID control interface.                // 与单个 HID 控制接口的活连接
pub struct WindowsHidDevice {                                     // 实现 RazerTransport
    handle: SendHandle,                                           // 已打开的 Win32 设备句柄
    pid: u16,                                                     // 产品 ID，用于查事务 ID 与设备档案
    name: String,                                                 // 从设备档案查得的显示名称
    /// Some control interfaces need HID report id 0x00 prepended to the 90B // 部分控制接口需要在 90 字节报文前加 1 字节 report id 0x00
    /// report. Tried both variants when opening.                  // 打开时两种变体都会尝试
    prefix_report_id: bool,                                       // 是否前置 report id 字节（线上 91 字节）
}

impl WindowsHidDevice {                                           // 打开与报文交换实现
    pub fn open(device: &DiscoveredDevice) -> Result<Self, TransportError> { // 不带 report id 前缀打开
        Self::open_ex(device, false)                              // 委托给 open_ex
    }                                                             // open 结束
    pub fn open_with_prefix(device: &DiscoveredDevice) -> Result<Self, TransportError> { // 带 report id 前缀打开
        Self::open_ex(device, true)                               // 委托给 open_ex
    }                                                             // open_with_prefix 结束

    fn open_ex(device: &DiscoveredDevice, prefix_report_id: bool) -> Result<Self, TransportError> { // 统一打开逻辑
        let wide: Vec<u16> = device.path.encode_wide().chain(std::iter::once(0)).collect(); // 路径转 UTF-16 空结尾
        // HidD_{Get,Set}Feature do not require GENERIC_READ/WRITE access. A // HidD_SetFeature/GetFeature 不需要 GENERIC_READ/WRITE
        // handle opened with dwDesiredAccess=0 is enough, and — crucially —  // 用 dwDesiredAccess=0 打开即可，且关键是即使雷云
        // succeeds even while Razer Synapse holds the device exclusively.    // 独占设备也能成功
        // Try full access first, then fall back to the query-only handle.    // 先尝试完全访问，失败再回退零访问查询句柄
        let mut handle = unsafe {                                 // 第一次尝试：GENERIC_READ | GENERIC_WRITE
            CreateFileW(                                          // 打开设备接口
                PCWSTR(wide.as_ptr()),                            // 路径
                GENERIC_READ_WRITE,                               // 读写权限
                SHARE_READ_WRITE,                                 // 共享读写
                None,                                             // 默认安全属性
                OPEN_EXISTING,                                    // 打开已存在
                FILE_FLAGS_AND_ATTRIBUTES(0),                     // 无特殊标志
                HANDLE::default(),                                // 无模板
            )                                                     // 调用结束
        };                                                        // unsafe 结束
        if handle.is_err() {                                      // 完全访问失败，回退零访问
            handle = unsafe {                                     // 第二次尝试
                CreateFileW(                                      // 打开设备接口
                    PCWSTR(wide.as_ptr()),                        // 路径
                    0,                                            // 仅查询权限（Feature 报文仍可用）
                    SHARE_READ_WRITE,                             // 共享读写
                    None,                                         // 默认安全属性
                    OPEN_EXISTING,                                // 打开已存在
                    FILE_FLAGS_AND_ATTRIBUTES(0),                 // 无特殊标志
                    HANDLE::default(),                            // 无模板
                )                                                 // 调用结束
            };                                                    // unsafe 结束
        }                                                         // 回退结束
        let handle = handle.map_err(|e| {                         // 两次都失败则返回 IO 错误
            TransportError::Io(format!(                           // 拼接错误详情
                "CreateFileW failed: {e} (last error {:?})",      // 包含 Win32 最后错误码
                unsafe { GetLastError() }                         // 获取线程最后错误码
            ))                                                    // 错误构造结束
        })?;                                                      // 提前返回错误
        Ok(Self {                                                 // 构造连接对象
            handle: SendHandle(handle),                           // 包装句柄
            pid: device.pid,                                      // 保存 PID
            name: if is_generic_product_name(&device.product) {    // 硬件自报名为空或泛化名时回退 PID 表
                devices::profile_for_pid(device.pid).name.to_string() // 查档案得显示名
            } else {                                               // 否则优先使用硬件自报的真实型号名
                device.product.clone()                             // 复制产品字符串
            },                                                     // 显示名确定
            prefix_report_id,                                     // 保存 report id 前缀模式
        })                                                        // 返回连接
    }                                                             // open_ex 结束

    fn exchange_once(&mut self, report: RazerReport) -> Result<RazerReport, TransportError> { // 单次 SetFeature → GetFeature 交换
        let mut wire = report.serialized().to_vec();              // 序列化为 90 字节 Vec
        if self.prefix_report_id {                                // 需要 HID report id 前缀
            wire.insert(0, 0x00); // HID report id 0              // 在头部插入 0x00，总长 91
        }                                                         // 前缀判断结束
        let ok = unsafe {                                         // 发送 Feature Report
            HidD_SetFeature(                                      // 写 Feature
                self.handle.0,                                    // 设备句柄
                wire.as_ptr() as *const core::ffi::c_void,        // 缓冲区指针
                wire.len() as u32,                                // 缓冲区长度（90 或 91）
            )                                                     // 调用结束
        };                                                        // unsafe 结束
        if !ok.as_bool() {                                        // 写失败
            return Err(TransportError::Io(format!(                // 返回 IO 错误
                "HidD_SetFeature failed: {:?}",                   // 错误描述
                unsafe { GetLastError() }                         // 附 Win32 错误码
            )));                                                  // 返回
        }                                                         // 写失败判断结束
        std::thread::sleep(RECEIVER_WAIT);                        // 等待 31 ms 让无线接收器/固件处理命令

        let mut buf = vec![0u8; wire.len()];                      // 分配同长度响应缓冲区
        let mut busy_retries = 0;                                 // BUSY 重试计数
        loop {                                                    // 读取响应，BUSY 时循环重试
            let ok = unsafe {                                     // 读取 Feature Report
                HidD_GetFeature(                                  // 读 Feature
                    self.handle.0,                                // 设备句柄
                    buf.as_mut_ptr() as *mut core::ffi::c_void,   // 输出缓冲区指针
                    buf.len() as u32,                             // 缓冲区长度
                )                                                 // 调用结束
            };                                                    // unsafe 结束
            if !ok.as_bool() {                                    // 读失败
                return Err(TransportError::Io(format!(            // 返回 IO 错误
                    "HidD_GetFeature failed: {:?}",               // 错误描述
                    unsafe { GetLastError() }                     // 附 Win32 错误码
                )));                                              // 返回
            }                                                     // 读失败判断结束
            let payload = if self.prefix_report_id { &buf[1..] } else { &buf[..] }; // 去掉 report id 前缀得到 90 字节报文
            let (parsed, crc_ok) =                                // 解析报文并校验 CRC
                RazerReport::parse(payload).ok_or(TransportError::BadResponse)?; // 长度不足返回 BadResponse
            if !crc_ok {                                          // CRC 不匹配仅告警不拒绝
                log::warn!("CRC mismatch on response (class={:#04x} id={:#04x})", payload[6], payload[7]); // 打印命令类与 ID
            }                                                     // CRC 判断结束
            log::debug!(                                          // 调试日志打印完整响应前 8 字节参数
                "reply status={:#04x} class={:#04x} id={:#04x} args={:02x?} crc_ok={} (req class={:#04x} id={:#04x})", // 格式串
                parsed.status, parsed.command_class, parsed.command_id, // 状态/类/ID
                &parsed.arguments[..8], crc_ok, report.command_class, report.command_id // 参数与请求对照
            );                                                    // 日志结束
            if parsed.status == RazerStatus::Busy as u8 && busy_retries < 4 { // 设备忙且重试未超 4 次
                busy_retries += 1;                                // 计数加一
                std::thread::sleep(RECEIVER_WAIT * busy_retries as u32); // 递增退避：31ms、62ms、93ms、124ms
                continue;                                         // 重新读取响应
            }                                                     // BUSY 重试结束
            return match RazerStatus::try_from(parsed.status).ok() { // 将状态码映射为 TransportError
                Some(RazerStatus::Successful) | Some(RazerStatus::New) => Ok(parsed), // 成功或 New 视为成功
                Some(RazerStatus::Busy) => Err(TransportError::Timeout), // 仍忙则报超时
                Some(RazerStatus::NotSupported) => Err(TransportError::NotSupported), // 不支持
                Some(RazerStatus::Failure) => Err(TransportError::CommandFailed), // 命令失败
                _ => Err(TransportError::Timeout),                // 未知状态按超时处理
            };                                                    // match 结束
        }                                                         // 读取循环结束
    }                                                             // exchange_once 结束
}                                                                 // impl WindowsHidDevice 结束

impl RazerTransport for WindowsHidDevice {                        // 实现传输 trait
    fn product_id(&self) -> u16 {                                 // 返回 PID
        self.pid                                                  // 直接返回缓存 PID
    }                                                             // product_id 结束
    fn product_name(&self) -> String {                            // 返回设备显示名
        self.name.clone()                                         // 克隆字符串
    }                                                             // product_name 结束
    fn send(&mut self, mut report: RazerReport) -> Result<RazerReport, TransportError> { // 发送前盖章事务 ID
        report.transaction_id = devices::transaction_id(self.pid); // 按 PID 查表填入事务 ID（0x1f 或 0x00）
        self.exchange_once(report)                                // 执行实际 HID 交换
    }                                                             // send 结束
}                                                                 // impl RazerTransport 结束

/// Read the HID feature-report length advertised by a collection. The Razer // 读取某个 HID 集合声明的 Feature Report 长度
/// control protocol uses a 90-byte report (or 91 with report-id 0 prepended); // 雷蛇控制协议使用 90 字节（或前置 report id 的 91 字节）
/// other collections (keyboard, consumer, etc.) use other lengths and reject  // 其他集合（键盘、多媒体键等）长度不同且会拒绝
/// our report with ERROR_INVALID_FUNCTION.                          // 我们的报文（返回 ERROR_INVALID_FUNCTION）
pub fn feature_report_len(device: &DiscoveredDevice) -> Option<u16> { // 获取能力长度，失败返回 None
    let wide: Vec<u16> = device.path.encode_wide().chain(std::iter::once(0)).collect(); // 路径转 UTF-16 空结尾
    // Preparsed data requires at least GENERIC_READ. Fall back to 0-access. // 获取预解析数据至少需要 GENERIC_READ，失败回退零访问
    let mut handle = unsafe {                                     // 第一次尝试：GENERIC_READ
        CreateFileW(                                              // 打开设备接口
            PCWSTR(wide.as_ptr()),                                // 路径
            0x8000_0000, // GENERIC_READ                          // 读权限
            SHARE_READ_WRITE,                                     // 共享读写
            None,                                                 // 默认安全属性
            OPEN_EXISTING,                                        // 打开已存在
            FILE_FLAGS_AND_ATTRIBUTES(0),                         // 无特殊标志
            HANDLE::default(),                                    // 无模板
        )                                                         // 调用结束
    };                                                            // unsafe 结束
    if handle.is_err() {                                          // 读权限失败，回退零访问
        handle = unsafe {                                         // 第二次尝试
            CreateFileW(                                          // 打开设备接口
                PCWSTR(wide.as_ptr()),                            // 路径
                0,                                                // 零访问
                SHARE_READ_WRITE,                                 // 共享读写
                None,                                             // 默认安全属性
                OPEN_EXISTING,                                    // 打开已存在
                FILE_FLAGS_AND_ATTRIBUTES(0),                     // 无特殊标志
                HANDLE::default(),                                // 无模板
            )                                                     // 调用结束
        };                                                        // unsafe 结束
    }                                                             // 回退结束
    let handle = handle.ok()?;                                    // 仍失败则返回 None
    let mut preparsed = PHIDP_PREPARSED_DATA::default();          // 准备接收预解析数据指针
    let ok = unsafe { HidD_GetPreparsedData(handle, &mut preparsed) }; // 获取 HID 预解析数据
    let result = if ok.as_bool() {                                // 获取成功
        let mut caps = HIDP_CAPS::default();                      // 准备接收 HID 能力结构
        let status = unsafe { HidP_GetCaps(preparsed, &mut caps) }; // 解析能力
        if status.0 == 0 {                                        // HIDP_STATUS_SUCCESS 为 0
            Some(caps.FeatureReportByteLength)                    // 返回 Feature Report 字节长度
        } else {                                                  // 解析失败
            None                                                  // 返回 None
        }                                                         // 状态判断结束
    } else {                                                      // 预解析获取失败
        None                                                      // 返回 None
    };                                                            // 结果判断结束
    unsafe {                                                      // 清理资源
        if ok.as_bool() {                                         // 仅当预解析数据成功获取时释放
            let _ = HidD_FreePreparsedData(preparsed);            // 释放 hid.dll 分配的内存
        }                                                         // 释放判断结束
        let _ = CloseHandle(handle);                              // 关闭设备句柄
    }                                                             // unsafe 结束
    result                                                        // 返回长度或 None
}                                                                 // feature_report_len 结束

/// Dump per-collection capabilities for diagnostics.              // 诊断命令：打印每个 HID 集合的能力与实际报文交换结果
pub fn probe(vendor_id: u16) -> Result<(), TransportError> {      // 对应 CLI `hidprobe`
    let devs = discover(vendor_id)?;                              // 枚举目标 VID 的所有接口
    if devs.is_empty() {                                          // 无设备
        return Err(TransportError::NotFound);                     // 返回未找到
    }                                                             // 空列表判断结束
    for (i, d) in devs.iter().enumerate() {                       // 逐个集合诊断
        let wide: Vec<u16> = d.path.encode_wide().chain(std::iter::once(0)).collect(); // 路径转宽字符
        // Try each access level and report where it fails.        // 依次尝试三种访问权限并记录失败原因
        for (label, access) in [                                  // 权限标签与访问掩码
            ("RW ", GENERIC_READ_WRITE),                          // 读写权限
            ("R  ", 0x8000_0000u32),                              // 仅读权限
            ("Q  ", 0u32),                                        // 零访问查询权限
        ] {                                                       // 权限循环开始
            let h = unsafe {                                      // 尝试以当前权限打开
                CreateFileW(                                      // 打开设备接口
                    PCWSTR(wide.as_ptr()),                        // 路径
                    access,                                       // 当前访问掩码
                    SHARE_READ_WRITE,                             // 共享读写
                    None,                                         // 默认安全属性
                    OPEN_EXISTING,                                // 打开已存在
                    FILE_FLAGS_AND_ATTRIBUTES(0),                 // 无特殊标志
                    HANDLE::default(),                            // 无模板
                )                                                 // 调用结束
            };                                                    // unsafe 结束
            match h {                                             // 按打开结果分支
                Ok(handle) => {                                   // 打开成功
                    let mut preparsed = PHIDP_PREPARSED_DATA::default(); // 准备接收预解析数据
                    let gp = unsafe { HidD_GetPreparsedData(handle, &mut preparsed) }; // 获取预解析
                    let caps_len = if gp.as_bool() {              // 成功时读取能力
                        let mut caps = HIDP_CAPS::default();      // 能力结构体
                        let st = unsafe { HidP_GetCaps(preparsed, &mut caps) }; // 解析能力
                        unsafe { let _ = HidD_FreePreparsedData(preparsed); } // 立即释放预解析内存
                        if st.0 == 0 { format!("{}", caps.FeatureReportByteLength) } else { format!("caps_err({:#x})", st.0) } // 成功输出长度，失败输出错误码
                    } else {                                      // 获取预解析失败
                        format!("prep_err({:?})", unsafe { GetLastError() }) // 输出 Win32 错误
                    };                                            // 能力长度确定
                    // Try raw get-feature at both candidate sizes. // 分别尝试 90 与 91 字节的原始 GetFeature
                    let mut gf_res = String::new();               // 收集 GetFeature 结果
                    for n in [90u32, 91u32] {                     // 两种候选长度
                        let mut buf = vec![0u8; n as usize];      // 分配缓冲区
                        let gf = unsafe {                         // 调用 GetFeature
                            HidD_GetFeature(                      // 读 Feature
                                handle,                           // 句柄
                                buf.as_mut_ptr() as *mut core::ffi::c_void, // 缓冲区指针
                                n,                                // 长度
                            )                                     // 调用结束
                        };                                        // unsafe 结束
                        gf_res.push_str(&format!(                 // 追加本次结果
                            "get{n}={} ",                         // 标签
                            if gf.as_bool() { "ok".into() }       // 成功
                            else { format!("err({:?})", unsafe { GetLastError() }) } // 失败附错误码
                        ));                                       // 追加结束
                    }                                             // 长度循环结束
                    // Try raw set-feature with a plausible 90-byte request, // 用全零报文尝试 SetFeature
                    // both with and without a leading report-id byte.       // 分别测试 90 字节与 91 字节（前置 report id）
                    let mut sf_res = String::new();               // 收集 SetFeature 结果
                    for n in [90u32, 91u32] {                     // 两种候选长度
                        let mut buf = vec![0u8; n as usize];      // 分配全零缓冲区
                        buf[0] = 0x00; // report id               // 首字节置 report id 0
                        let sf = unsafe {                         // 调用 SetFeature
                            HidD_SetFeature(                      // 写 Feature
                                handle,                           // 句柄
                                buf.as_mut_ptr() as *mut core::ffi::c_void, // 缓冲区指针
                                n,                                // 长度
                            )                                     // 调用结束
                        };                                        // unsafe 结束
                        sf_res.push_str(&format!(                 // 追加本次结果
                            "set{n}={} ",                         // 标签
                            if sf.as_bool() { "ok".into() }       // 成功
                            else { format!("err({:?})", unsafe { GetLastError() }) } // 失败附错误码
                        ));                                       // 追加结束
                    }                                             // 长度循环结束
                    // If this collection accepted a 91-byte feature report, // 若该集合接受 91 字节 Feature 报告
                    // run a batch of real command exchanges and dump replies. // 则跑一批真实查询命令并打印响应
                    let mut exch_lines: Vec<String> = Vec::new(); // 收集交换结果行
                    if sf_res.contains("set91=ok") {              // 91 字节写入被接受
                        let commands: Vec<(&str, RazerReport)> = vec![ // 待探测的命令列表
                            ("poll ", Commands::get_polling_rate()), // 经典轮询率
                            ("poll2", Commands::get_polling_rate2()), // rate2 轮询率
                            ("fw   ", Commands::get_firmware_version()), // 固件版本
                            ("serial", Commands::get_serial()),  // 序列号
                            ("batt ", Commands::get_battery_level()), // 电量
                            ("dpi86", {                           // DPI 查询 0x86
                                let mut r = RazerReport::new(0x04, 0x86, 0x26); // 构造报文
                                r.arguments[0] = 0x01;            // VARSTORE
                                r                                 // 返回报文
                            }),                                   // dpi86 结束
                            ("dpi85", {                           // DPI 查询 0x85
                                let mut r = RazerReport::new(0x04, 0x85, 0x07); // 构造报文
                                r.arguments[0] = 0x01;            // VARSTORE
                                r                                 // 返回报文
                            }),                                   // dpi85 结束
                            ("dpi81", RazerReport::new(0x04, 0x81, 0x03)), // DPI 查询 0x81
                            ("dpi01", RazerReport::new(0x04, 0x01, 0x2A)), // DPI 查询 0x01
                        ];                                        // 命令列表结束
                        for (name, report) in commands {          // 逐条执行真实交换
                            let mut report = report;              // 取得可变所有权以填事务 ID
                            report.transaction_id = devices::transaction_id(d.pid); // 盖章事务 ID
                            let mut wire = report.serialized().to_vec(); // 序列化 90 字节
                            wire.insert(0, 0x00); // report id prefix -> 91 bytes // 前置 report id 得 91 字节
                            let sf = unsafe {                     // 发送命令
                                HidD_SetFeature(                  // 写 Feature
                                    handle,                       // 句柄
                                    wire.as_ptr() as *const core::ffi::c_void, // 缓冲区指针
                                    wire.len() as u32,            // 长度 91
                                )                                 // 调用结束
                            };                                    // unsafe 结束
                            if !sf.as_bool() {                    // 写失败
                                exch_lines.push(format!("{name}: setfeature err({:?})", unsafe { GetLastError() })); // 记录错误
                                continue;                         // 跳到下一条命令
                            }                                     // 写失败判断结束
                            std::thread::sleep(RECEIVER_WAIT);    // 等待 31 ms
                            let mut buf = vec![0u8; 91];          // 分配 91 字节响应缓冲区
                            let gf = unsafe {                     // 读取响应
                                HidD_GetFeature(                  // 读 Feature
                                    handle,                       // 句柄
                                    buf.as_mut_ptr() as *mut core::ffi::c_void, // 缓冲区指针
                                    buf.len() as u32,             // 长度 91
                                )                                 // 调用结束
                            };                                    // unsafe 结束
                            if !gf.as_bool() {                    // 读失败
                                exch_lines.push(format!("{name}: getfeature err({:?})", unsafe { GetLastError() })); // 记录错误
                                continue;                         // 跳到下一条命令
                            }                                     // 读失败判断结束
                            let payload = &buf[1..];              // 去掉 report id 前缀
                            if let Some((parsed, crc_ok)) = RazerReport::parse(payload) { // 解析 90 字节报文
                                exch_lines.push(format!(          // 记录响应摘要
                                    "{name}: status={:#04x} class={:#04x} id={:#04x} args={:02x?} crc_ok={}", // 格式串
                                    parsed.status, parsed.command_class, parsed.command_id, // 状态/类/ID
                                    &parsed.arguments[..8], crc_ok // 前 8 字节参数与 CRC 标志
                                ));                               // 记录结束
                            } else {                              // 解析失败
                                exch_lines.push(format!("{name}: parse failed")); // 记录解析失败
                            }                                     // 解析判断结束
                        }                                         // 命令循环结束
                    }                                             // 91 字节探测结束
                    unsafe { let _ = CloseHandle(handle); }       // 关闭当前权限打开的句柄
                    println!(                                     // 打印该权限级别的诊断摘要
                        "  [{i:02}] {label} open=OK  caps={caps_len}  {gf_res} {sf_res} pid={:#06x}", // 格式串
                        d.pid                                     // PID
                    );                                            // 打印结束
                    for line in &exch_lines {                     // 逐行打印真实命令响应
                        println!("        {line}");               // 缩进输出
                    }                                             // 循环结束
                }                                                 // 打开成功分支结束
                Err(_) => {                                       // 打开失败
                    println!(                                     // 打印错误码
                        "  [{i:02}] {label} open=ERR({:?})",       // 格式串
                        unsafe { GetLastError() }                 // Win32 错误码
                    );                                            // 打印结束
                }                                                 // 打开失败分支结束
            }                                                     // match 结束
        }                                                         // 权限循环结束
    }                                                             // 设备循环结束
    Ok(())                                                        // 诊断完成
}                                                                 // probe 结束

/// Open the best control interface for a Razer mouse: prefer registry-known // 打开雷蛇鼠标的最佳控制接口：优先已知 PID
/// PIDs, then the one that successfully answers a polling-rate read. // 与能成功应答命令的接口
pub fn open_best(vendor_id: u16) -> Result<WindowsHidDevice, TransportError> { // 自动选择可用 HID 接口
    let mut devs = discover(vendor_id)?;                          // 枚举所有接口
    if devs.is_empty() {                                          // 无设备
        return Err(TransportError::NotFound);                     // 返回未找到
    }                                                             // 空列表判断结束
    // A composite USB mouse exposes several HID collections; some report // 复合 USB 鼠标会暴露多个 HID 集合，部分集合只上报
    // a generic class string. Pick the most informative name among all     // 泛化类别名。从同一 PID 的所有接口中取信息量最大的
    // collections of the same PID and share it with the chosen interface.  // 产品名，并同步给最终选中的控制接口
    for i in 0..devs.len() {                                       // 遍历每个接口
        let pid = devs[i].pid;                                    // 当前接口 PID
        if let Some(best) = devs.iter()                            // 在所有接口中查找
            .filter(|d| d.pid == pid && !is_generic_product_name(&d.product)) // 同 PID 且非泛化名
            .max_by_key(|d| d.product.len())                      // 取最长（信息最完整）的产品名
            .map(|d| d.product.clone())                           // 克隆该名称
        {                                                         // 找到有效名称
            devs[i].product = best.clone();                       // 同步到当前接口
        }                                                         // 名称同步结束
    }                                                             // 同步循环结束
    // Collections advertising a 90/91-byte feature report are the Razer // 声明 90/91 字节 Feature Report 的集合即雷蛇控制接口
    // control interface; probe them before anything else.
    devs.sort_by_key(|d| {                                        // 按优先级排序（越小越优先）
        let len = feature_report_len(d).unwrap_or(0);             // 读取 Feature Report 长度
        let is_control = len == 90 || len == 91;                  // 是否为控制接口
        (                                                         // 元组字典序比较
            !is_control,                                          // 控制接口优先（false < true）
            !devices::registry().contains_key(&d.pid),            // 已知 PID 优先
            d.pid,                                                // 最后按 PID 稳定排序
        )                                                         // 排序键构造结束
    });                                                           // 排序结束

    let mut last_error = TransportError::NotFound;                // 记录最后一次错误
    for dev in devs {                                             // 逐个候选接口尝试
        for prefix in [false, true] {                             // 依次尝试不带/带 report id 前缀
            // A collection may be grabbed exclusively by Synapse. That is not // 某集合可能被雷云独占，不应立即放弃
            // fatal: keep trying the remaining collections instead of bailing. // 继续尝试其余集合
            let mut handle = if prefix {                          // 带前缀分支
                match WindowsHidDevice::open_with_prefix(&dev) {  // 尝试带前缀打开
                    Ok(h) => h,                                   // 成功
                    Err(e) => {                                   // 失败
                        log::debug!("open (prefix={prefix}) {:?} failed: {e}", dev.path); // 记录调试日志
                        last_error = e;                           // 保存最后一次错误
                        continue;                                 // 尝试下一种模式
                    }                                             // 错误处理结束
                }                                                 // match 结束
            } else {                                              // 不带前缀分支
                match WindowsHidDevice::open(&dev) {              // 尝试不带前缀打开
                    Ok(h) => h,                                   // 成功
                    Err(e) => {                                   // 失败
                        log::debug!("open (prefix={prefix}) {:?} failed: {e}", dev.path); // 记录调试日志
                        last_error = e;                           // 保存最后一次错误
                        continue;                                 // 尝试下一种模式
                    }                                             // 错误处理结束
                }                                                 // match 结束
            };                                                    // 打开分支结束
            // Probe with a universally-supported read (firmware version). // 用几乎所有设备都支持的固件查询验证接口
            // Polling-rate is not: newer mice return NotSupported for the  // 不用轮询率探测：新鼠标会拒绝经典轮询命令
            // classic command, which must not disqualify a valid interface. // 从而误判有效接口不可用
            match send_with_retry(&mut handle, Commands::get_firmware_version(), DEFAULT_ATTEMPTS) { // 发送验证报文
                Ok(_) => return Ok(handle),                       // 收到响应，认定此接口可用
                Err(e) => last_error = e,                         // 失败则记录并继续尝试
            }                                                     // match 结束
        }                                                         // 前缀循环结束
    }                                                             // 候选循环结束
    Err(last_error)                                               // 全部失败，返回最后一次错误
}                                                                 // open_best 结束

impl Drop for WindowsHidDevice {                                  // 析构时自动关闭 Win32 句柄
    fn drop(&mut self) {                                          // Drop trait 实现
        unsafe {                                                  // 调用 CloseHandle
            let _ = CloseHandle(self.handle.0);                   // 忽略关闭错误
        }                                                         // unsafe 结束
    }                                                             // drop 结束
}                                                                 // impl Drop 结束
