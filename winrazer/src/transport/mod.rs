// SPDX-License-Identifier: GPL-2.0-or-later

pub mod mock;
pub mod hidwin;

use crate::protocol::RazerReport;
use std::time::Duration;

/// Receiver wait mirroring OpenRazer's RAZER_NEW_MOUSE_RECEIVER_WAIT_US = 31000us.
pub const RECEIVER_WAIT: Duration = Duration::from_micros(31_000);
pub const DEFAULT_ATTEMPTS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    NotFound,
    NotSupported,
    Timeout,
    Io(String),
    BadResponse,
    CommandFailed,
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "device not found"),
            Self::NotSupported => write!(f, "command not supported on this device"),
            Self::Timeout => write!(f, "device timed out"),
            Self::Io(s) => write!(f, "I/O error: {s}"),
            Self::BadResponse => write!(f, "bad response from device"),
            Self::CommandFailed => write!(f, "command failed"),
        }
    }
}

impl std::error::Error for TransportError {}

/// What MouseController needs from a connected mouse, on either link
/// (USB HID over cable/dongle, or emulated/mock). Both speak RazerReport.
pub trait RazerTransport: Send {
    fn product_id(&self) -> u16;
    fn product_name(&self) -> String;
    fn is_bluetooth(&self) -> bool {
        false
    }
    fn send(&mut self, report: RazerReport) -> Result<RazerReport, TransportError>;
}

/// The retry ladder both transports share. Falls through to the last error.
/// NotSupported / NotFound are deterministic - retrying can't change them.
pub fn send_with_retry<T: RazerTransport>(
    transport: &mut T,
    report: RazerReport,
    attempts: usize,
) -> Result<RazerReport, TransportError> {
    let mut last_error = TransportError::Timeout;
    for attempt in 0..attempts {
        match transport.send(report.clone()) {
            Ok(reply) => return Ok(reply),
            Err(TransportError::NotSupported) => return Err(TransportError::NotSupported),
            Err(TransportError::NotFound) => return Err(TransportError::NotFound),
            Err(e) => {
                last_error = e;
                if attempt < attempts - 1 {
                    std::thread::sleep(Duration::from_millis(50 * (attempt as u64 + 1)));
                }
            }
        }
    }
    Err(last_error)
}
