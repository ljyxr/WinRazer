// SPDX-License-Identifier: GPL-2.0-or-later                      // 开源许可证声明
// Exact port of MacRazer's RazerReport.swift (itself a port of OpenRazer's // 精确移植自 MacRazer 的 RazerReport.swift（其本身移植自 OpenRazer 的
// struct razer_report, 90 bytes on the wire).                    // struct razer_report，线上长度为 90 字节）

/// 90-byte HID feature report (report id 0).                      // 90 字节 HID Feature Report（报告 ID 为 0）
///
/// Wire layout (big-endian remaining_packets):                    // 线上字节布局（remaining_packets 为大端）
///   [0]      status                                              // 响应状态码
///   [1]      transaction_id                                     // 事务 ID，用于匹配请求与响应
///   [2..3]   remaining_packets (be16)                           // 剩余分包数，大端 16 位
///   [4]      protocol_type (0x00)                               // 协议类型，固定 0x00
///   [5]      data_size                                          // 有效参数长度
///   [6]      command_class                                      // 命令类（如 0x00 系统、0x04 DPI、0x07 电量）
///   [7]      command_id                                         // 命令 ID（如 0x85 轮询、0x86 DPI）
///   [8..87]  arguments[80]                                      // 80 字节参数区
///   [88]     crc (xor of bytes [2..87])                         // CRC 校验，等于 [2..87] 的异或
///   [89]     reserved (0x00)                                    // 保留字节，固定 0x00
#[derive(Clone, Debug, PartialEq, Eq)]                            // 派生克隆、调试、相等比较
pub struct RazerReport {                                          // 与 HID 线上报文一一对应的结构体
    pub status: u8,                                               // 响应状态（见 RazerStatus）
    pub transaction_id: u8,                                       // 事务 ID，通常为 0x1f
    pub remaining_packets: u16,                                   // 剩余包数，单包命令为 0
    pub protocol_type: u8,                                        // 协议类型，恒为 0x00
    pub data_size: u8,                                            // arguments 中有效字节数
    pub command_class: u8,                                        // 命令大类
    pub command_id: u8,                                           // 命令子类
    pub arguments: [u8; 80],                                      // 定长 80 字节参数数组，不足补 0
}

impl Default for RazerReport {                                    // 提供全零默认报文
    fn default() -> Self {                                        // Default trait 实现
        Self {                                                    // 所有字段初始化为 0
            status: 0,                                            // 状态为 New
            transaction_id: 0,                                    // 事务 ID 待传输层填充
            remaining_packets: 0,                                 // 单包传输
            protocol_type: 0,                                     // 默认协议类型
            data_size: 0,                                         // 无参数
            command_class: 0,                                     // 未指定命令类
            command_id: 0,                                        // 未指定命令 ID
            arguments: [0u8; 80],                                 // 参数区清零
        }                                                         // 结构体字面量结束
    }                                                             // default 结束
}                                                                 // impl Default 结束

impl RazerReport {                                                // 报文构造、序列化与解析
    pub const WIRE_SIZE: usize = 90;                              // HID 线上报文固定长度

    /// Mirror of get_razer_report(command_class, command_id, data_size). // 对应 OpenRazer 的报文构造函数
    pub fn new(command_class: u8, command_id: u8, data_size: u8) -> Self { // 仅需指定命令类、命令 ID 与参数长度
        Self {                                                    // 填充命令字段，其余字段取默认值
            command_class,                                        // 设置命令类
            command_id,                                           // 设置命令 ID
            data_size,                                            // 设置参数长度
            ..Default::default()                                  // 其余字段使用全零默认值
        }                                                         // 返回新报文
    }                                                             // new 结束

    /// Serialize to the 90-byte wire buffer, computing the CRC.   // 序列化为 90 字节缓冲区并计算 CRC
    pub fn serialized(&self) -> [u8; Self::WIRE_SIZE] {            // 按硬件布局排布每个字段
        let mut b = [0u8; Self::WIRE_SIZE];                       // 分配 90 字节全零缓冲区
        b[0] = self.status;                                       // 写入状态码
        b[1] = self.transaction_id;                               // 写入事务 ID
        b[2] = ((self.remaining_packets >> 8) & 0xFF) as u8;      // 写入剩余包数高字节（大端）
        b[3] = (self.remaining_packets & 0xFF) as u8;             // 写入剩余包数低字节
        b[4] = self.protocol_type;                                // 写入协议类型
        b[5] = self.data_size;                                    // 写入参数有效长度
        b[6] = self.command_class;                                // 写入命令类
        b[7] = self.command_id;                                   // 写入命令 ID
        b[8..88].copy_from_slice(&self.arguments);                // 拷贝 80 字节参数区
        b[88] = Self::crc(&b);                                    // 计算并写入 CRC（此时 b[88] 仍为 0）
        b[89] = 0;                                                // 保留字节固定为 0
        b                                                         // 返回线上缓冲区
    }                                                             // serialized 结束

    /// Parse a 90-byte response buffer back into a report.        // 将 90 字节响应缓冲区解析回结构体
    /// CRC mismatch is reported via the returned tuple's bool flag rather than // CRC 不匹配仅通过布尔标志上报，不直接丢弃报文
    /// rejecting the report (matches MacRazer's diagnostic-only behaviour). // 与 MacRazer 仅作诊断提示的行为保持一致
    pub fn parse(b: &[u8]) -> Option<(Self, bool)> {               // 返回 (报文, CRC 是否正确)，长度不足返回 None
        if b.len() < Self::WIRE_SIZE {                            // 长度不足 90 字节无法解析
            return None;                                          // 返回 None 表示无效响应
        }                                                         // 长度校验结束
        let mut r = Self::new(b[6], b[7], b[5]);                  // 从命令类/命令 ID/参数长度构造基础报文
        r.status = b[0];                                          // 回填状态码
        r.transaction_id = b[1];                                  // 回填事务 ID
        r.remaining_packets = ((b[2] as u16) << 8) | (b[3] as u16); // 大端合并剩余包数
        r.protocol_type = b[4];                                   // 回填协议类型
        r.arguments.copy_from_slice(&b[8..88]);                   // 拷贝 80 字节参数区
        let crc_ok = b[88] == Self::crc(b);                       // 比对响应 CRC 与本地计算值
        Some((r, crc_ok))                                         // 返回报文及 CRC 校验结果
    }                                                             // parse 结束

    /// Mirror of razer_calculate_crc: xor of bytes index 2..87 inclusive. // 对应 OpenRazer 的 CRC 算法：索引 2 到 87 逐字节异或
    pub fn crc(buffer: &[u8]) -> u8 {                              // 输入为完整 90 字节缓冲区
        let mut crc = 0u8;                                        // 异或初值为 0
        for &byte in buffer.iter().skip(2).take(86) {             // 跳过前 2 字节，取 86 字节（索引 2..=87）
            crc ^= byte;                                          // 逐字节异或累积
        }                                                         // 循环结束
        crc                                                       // 返回 1 字节 CRC
    }                                                             // crc 结束
}                                                                 // impl RazerReport 结束

/// Response status codes (razercommon.h "Report Responses").      // 响应状态码，来自 OpenRazer 的 razercommon.h
#[repr(u8)]                                                       // 内存布局与 u8 一致，便于从报文字节直接转换
#[derive(Clone, Copy, Debug, PartialEq, Eq)]                      // 派生轻量复制、调试与比较
pub enum RazerStatus {                                            // 六种硬件响应状态
    New = 0x00,                                                   // 新请求/初始状态
    Busy = 0x01,                                                  // 设备忙，需稍后重试
    Successful = 0x02,                                            // 命令执行成功
    Failure = 0x03,                                               // 命令执行失败
    Timeout = 0x04,                                               // 设备响应超时
    NotSupported = 0x05,                                          // 该型号不支持此命令
}

impl TryFrom<u8> for RazerStatus {                                 // 实现从 u8 到枚举的安全转换
    type Error = ();                                              // 非法状态码返回单元错误
    fn try_from(value: u8) -> Result<Self, Self::Error> {          // 匹配单个字节
        match value {                                             // 按状态码分支
            0x00 => Ok(Self::New),                                // 0x00 → New
            0x01 => Ok(Self::Busy),                               // 0x01 → Busy
            0x02 => Ok(Self::Successful),                         // 0x02 → Successful
            0x03 => Ok(Self::Failure),                            // 0x03 → Failure
            0x04 => Ok(Self::Timeout),                            // 0x04 → Timeout
            0x05 => Ok(Self::NotSupported),                       // 0x05 → NotSupported
            _ => Err(()),                                         // 未知状态码返回 Err
        }                                                         // match 结束
    }                                                             // try_from 结束
}                                                                 // impl TryFrom 结束

#[cfg(test)]                                                      // 仅在测试编译时启用
mod tests {                                                       // 报文层单元测试
    use super::*;                                                 // 导入上层定义

    #[test]                                                       // 测试：序列化字节布局与 Swift 移植一致
    fn serialized_layout_matches_swift_port() {                   // 逐字节核对关键偏移
        let mut r = RazerReport::new(0x00, 0x05, 0x01);           // 构造系统类 0x05 命令，参数长 1
        r.transaction_id = 0x1f;                                  // 设置事务 ID 0x1f
        r.arguments[0] = 0x01; // 1000 Hz                          // 参数首字节 0x01 代表 1000 Hz
        let wire = r.serialized();                                // 序列化为 90 字节
        assert_eq!(wire.len(), 90);                               // 断言长度正确
        assert_eq!(wire[0], 0);                                   // 断言状态字段为 0
        assert_eq!(wire[1], 0x1f);                                // 断言事务 ID 偏移正确
        assert_eq!(wire[5], 0x01);                                // 断言 data_size 偏移正确
        assert_eq!(wire[6], 0x00);                                // 断言 command_class 偏移正确
        assert_eq!(wire[7], 0x05);                                // 断言 command_id 偏移正确
        assert_eq!(wire[8], 0x01);                                // 断言参数区起始偏移正确
        assert_eq!(wire[89], 0);                                  // 断言保留字节为 0
        assert_eq!(wire[88], RazerReport::crc(&wire));            // 断言 CRC 字段正确
    }                                                             // 用例结束

    #[test]                                                       // 测试：CRC 算法确实是索引 2..87 的异或
    fn crc_is_xor_of_bytes_2_to_87() {                            // 在三个偏移放置非零字节
        let mut buf = [0u8; 90];                                  // 全零 90 字节缓冲区
        buf[2] = 0x12;                                            // 起始位置置 0x12
        buf[50] = 0x34;                                           // 中间位置置 0x34
        buf[87] = 0x56;                                           // 结束位置置 0x56
        assert_eq!(RazerReport::crc(&buf), 0x12 ^ 0x34 ^ 0x56);   // 断言返回值等于三字节异或
    }                                                             // 用例结束

    #[test]                                                       // 测试：序列化与解析往返一致
    fn parse_roundtrip() {                                        // 构造电量响应报文并解析
        let mut r = RazerReport::new(0x07, 0x80, 0x02);           // 电量类 0x07、命令 0x80、长度 2
        r.status = 0x02;                                          // 状态为成功
        r.transaction_id = 0x1f;                                  // 事务 ID 0x1f
        r.arguments[1] = 200;                                     // 参数二为电量 200（满电）
        let wire = r.serialized();                                // 序列化
        let (parsed, crc_ok) = RazerReport::parse(&wire).unwrap(); // 解析回来
        assert!(crc_ok);                                          // CRC 应正确
        assert_eq!(parsed.status, 0x02);                          // 状态一致
        assert_eq!(parsed.command_class, 0x07);                   // 命令类一致
        assert_eq!(parsed.command_id, 0x80);                      // 命令 ID 一致
        assert_eq!(parsed.arguments[1], 200);                     // 参数一致
    }                                                             // 用例结束

    #[test]                                                       // 测试：短缓冲区被拒绝
    fn parse_rejects_short_buffer() {                             // 传入 89 字节
        assert!(RazerReport::parse(&[0u8; 89]).is_none());        // 断言返回 None
    }                                                             // 用例结束

    #[test]                                                       // 测试：CRC 不匹配只标记不拒绝
    fn crc_mismatch_is_flagged_not_rejected() {                   // 故意篡改一个字节
        let mut wire = RazerReport::new(0, 5, 1).serialized();    // 构造正常报文
        wire[20] ^= 0xff;                                         // 翻转参数区某一位
        let (_, crc_ok) = RazerReport::parse(&wire).unwrap();     // 仍能解析出报文
        assert!(!crc_ok);                                         // 但 CRC 标志应为 false
    }                                                             // 用例结束
}                                                                 // 测试模块结束
