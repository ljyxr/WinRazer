// SPDX-License-Identifier: GPL-2.0-or-later
// Button remapping and gesture recognition via a low-level Windows mouse hook.
// Port of the CGEvent-tap portions of MacRazer to WH_MOUSE_LL + SendInput.
//
// Design: the hook callback is kept minimal (only record timestamps and
// movement); gestures are decoded on the hook thread with a tiny state machine.
// No polling loop, no allocations in the common path.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64};
use std::sync::Arc;

/// An action a side button (or gesture direction) can be remapped to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ButtonAction {
    #[default]
    None,
    /// Send a keyboard shortcut (VK codes), e.g. Ctrl+C -> [0x11, 0x43].
    Keys { vks: Vec<u8> },
    /// Simulate a mouse click button (VK_LBUTTON etc).
    Click { vk: u8 },
    /// Media / volume key.
    Media { vk: u8 },
    /// Cycle DPI stage (handled by controller, signalled via counter).
    DpiNext,
}

/// Gesture actions for the four directions.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GestureMap {
    #[serde(default)]
    pub up: ButtonAction,
    #[serde(default)]
    pub down: ButtonAction,
    #[serde(default)]
    pub left: ButtonAction,
    #[serde(default)]
    pub right: ButtonAction,
}

/// Shared state for the gesture recognizer.
#[derive(Debug, Default)]
pub struct GestureState {
    pub down_at_ms: AtomicU64,
    pub down_x: AtomicI32,
    pub down_y: AtomicI32,
    pub active: Arc<AtomicBool>,
    pub triggered: Arc<AtomicBool>,
}

/// Recognize a gesture from a start point, current point and threshold.
/// Returns the direction index (0=up,1=down,2=left,3=right) or None.
pub fn recognize_gesture(dx: i32, dy: i32, threshold: i32) -> Option<usize> {
    let ax = dx.abs();
    let ay = dy.abs();
    if ax.max(ay) < threshold {
        return None;
    }
    if ax > ay {
        Some(if dx > 0 { 3 } else { 2 }) // right / left
    } else {
        Some(if dy > 0 { 1 } else { 0 }) // down / up
    }
}

/// Shared counters used to signal the controller from the low-level hook.
#[derive(Debug, Default)]
pub struct HookSignals {
    pub dpi_next: Arc<AtomicU64>,
    pub gesture_count: Arc<AtomicU64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gesture_directions() {
        assert_eq!(recognize_gesture(0, -60, 50), Some(0)); // up
        assert_eq!(recognize_gesture(0, 60, 50), Some(1));  // down
        assert_eq!(recognize_gesture(-60, 0, 50), Some(2)); // left
        assert_eq!(recognize_gesture(60, 0, 50), Some(3));  // right
        assert_eq!(recognize_gesture(10, 10, 50), None);
    }

    #[test]
    fn button_action_serde() {
        let a = ButtonAction::Keys { vks: vec![0x11, 0x43] };
        let json = serde_json::to_string(&a).unwrap();
        let back: ButtonAction = serde_json::from_str(&json).unwrap();
        assert_eq!(back, a);
    }
}
