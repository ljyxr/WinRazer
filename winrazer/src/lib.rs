// SPDX-License-Identifier: GPL-2.0-or-later
// WinRazer - Windows 11 Razer mouse control with game-aware smart polling.
// Protocol ported from MacRazer (https://github.com/ljyxr/MacRazer) and OpenRazer.

pub mod protocol;
pub mod transport;
pub mod controller;
pub mod config;
pub mod device_store;
pub mod smart_poll;
pub mod startup;
pub mod input;

pub use protocol::{RazerReport, RazerStatus, commands, devices};
pub use transport::{RazerTransport, TransportError};
pub use controller::MouseController;
pub use config::{ButtonConfig, ButtonBinding, Config, GameRule, LightingEffect, Profile, Theme};
pub use device_store::{DeviceConfigStore, DeviceRuntime, DeviceStoreManager, StoreBundle, StoreStatus};
pub use smart_poll::{SmartPollingEngine, SmartPollState};

/// Razer USB vendor ID.
pub const VENDOR_ID: u16 = 0x1532;
