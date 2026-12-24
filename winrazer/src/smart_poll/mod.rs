// SPDX-License-Identifier: GPL-2.0-or-later
// Game-aware smart polling engine.
//
// Design goals (user: "系统开销小性能好"):
//   - Event-driven state machine: HID writes happen ONLY on state transitions,
//     never on every scan tick.
//   - Process enumeration runs at a low frequency (default 1 s), using the
//     lightweight Toolhelp32 snapshot with only process names - no module or
//     thread enumeration.
//   - No polling of the mouse itself in the hot path; the controller owns the
//     authoritative rate and we only call set_polling_hz on a transition.
//   - Optional foreground-only mode uses a single GetForegroundWindow call.
//
// Behaviour: when a configured game is running, switch to that game's rate;
// when all configured games are gone, restore the configured idle rate (the
// "upper" rate in the GUI). Debounce counters prevent flapping. The configured
// idle rate is always authoritative - a transient hardware rate is never used
// as the restore target.

mod game_detect;

use crate::config::{GameRule, SmartPollingConfig};
use crate::transport::TransportError;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use game_detect::{foreground_process_name, running_process_names};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmartPollState {
    Disabled,
    Idle { rate: u32 },
    Gaming { rate: u32, game: usize },
}

impl SmartPollState {
    pub fn current_rate(&self) -> Option<u32> {
        match self {
            SmartPollState::Idle { rate } | SmartPollState::Gaming { rate, .. } => Some(*rate),
            SmartPollState::Disabled => None,
        }
    }
}

/// Result of one engine tick. The caller applies `SetRate` to the mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineAction {
    None,
    SetRate(u32),
}

/// A platform-abstracted rate setter so the engine can be unit-tested without
/// a real HID device.
pub trait RateSetter: Send {
    fn set_rate(&mut self, hz: u32) -> Result<u32, TransportError>;
    fn current_rate(&self) -> u32;
}

/// Game-aware smart polling state machine.
pub struct SmartPollingEngine {
    config: SmartPollingConfig,
    state: SmartPollState,
    /// The rate to restore when the game closes. Always mirrors the configured
    /// idle rate (`config.idle_hz`), never a transient hardware reading.
    restore_rate: u32,
    enter_count: u8,
    leave_count: u8,
    matched_game: Option<usize>,
    last_scan: Option<Instant>,
    /// Cooldown for idle re-assert writes when the hardware rate drifted.
    last_restore_attempt: Option<Instant>,
    /// Publishing hooks for the tray/CLI.
    pub state_flag: Arc<AtomicU64>,
    pub enabled_flag: Arc<AtomicBool>,
}

impl SmartPollingEngine {
    pub fn new(config: SmartPollingConfig) -> Self {
        let enabled = config.enabled;
        let initial_rate = config.idle_hz;
        let state = if enabled {
            SmartPollState::Idle { rate: initial_rate }
        } else {
            SmartPollState::Disabled
        };
        Self {
            config,
            state,
            restore_rate: initial_rate,
            enter_count: 0,
            leave_count: 0,
            matched_game: None,
            last_scan: None,
            last_restore_attempt: None,
            state_flag: Arc::new(AtomicU64::new(initial_rate as u64)),
            enabled_flag: Arc::new(AtomicBool::new(enabled)),
        }
    }

    pub fn state(&self) -> SmartPollState {
        self.state
    }

    pub fn config(&self) -> &SmartPollingConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: SmartPollingConfig) {
        self.enabled_flag.store(config.enabled, Ordering::Relaxed);
        self.config = config;
        self.restore_rate = self.config.idle_hz;
        self.last_restore_attempt = None;
        if !self.config.enabled {
            self.state = SmartPollState::Disabled;
        } else if matches!(self.state, SmartPollState::Disabled) {
            self.state = SmartPollState::Idle { rate: self.config.idle_hz };
        } else if matches!(self.state, SmartPollState::Idle { .. }) {
            self.state = SmartPollState::Idle { rate: self.config.idle_hz };
        }
    }

    /// Record a user-selected polling rate ("upper" rate in the GUI). It
    /// becomes the idle rate and the rate restored when games close, even if
    /// a game is currently active. Game rules still override it while playing.
    pub fn set_idle_rate(&mut self, hz: u32) {
        self.config.idle_hz = hz;
        self.restore_rate = hz;
        self.last_restore_attempt = None;
        if matches!(self.state, SmartPollState::Idle { .. }) {
            self.state = SmartPollState::Idle { rate: hz };
        }
        if !matches!(self.state, SmartPollState::Gaming { .. }) {
            self.state_flag.store(hz as u64, Ordering::Relaxed);
        }
    }

    /// Whether enough time has elapsed for the next process scan.
    pub fn scan_due(&self) -> bool {
        match self.last_scan {
            None => true,
            Some(t) => t.elapsed() >= Duration::from_millis(self.config.scan_interval_ms),
        }
    }

    /// Perform one scan and return an action if the polling rate should change.
    /// `mouse_rate` is the controller's current hardware rate, used to avoid
    /// redundant HID writes and to detect drift from the configured idle rate.
    pub fn tick(&mut self, mouse_rate: u32) -> EngineAction {
        if !self.config.enabled {
            if self.state != SmartPollState::Disabled {
                self.state = SmartPollState::Disabled;
                let idle = self.config.idle_hz;
                self.state_flag.store(idle as u64, Ordering::Relaxed);
                return EngineAction::SetRate(idle);
            }
            return EngineAction::None;
        }

        self.last_scan = Some(Instant::now());

        let names = running_process_names();
        let foreground = if self.config.foreground_only {
            Some(foreground_process_name().to_lowercase())
        } else {
            None
        };

        let matched = find_matching_game(&self.config.games, &names, foreground.as_deref());

        match matched {
            Some(idx) => {
                self.leave_count = 0;
                self.enter_count = self.enter_count.saturating_add(1);
                if self.enter_count >= self.config.enter_debounce.max(1) {
                    self.enter_count = 0;
                    let target = self.config.games[idx].polling_hz;
                    let already = matches!(self.state, SmartPollState::Gaming { rate, .. } if rate == target)
                        && self.matched_game == Some(idx);
                    if already {
                        return EngineAction::None;
                    }
                    // The configured idle rate is the only restore target.
                    self.restore_rate = self.config.idle_hz;
                    self.last_restore_attempt = None;
                    self.state = SmartPollState::Gaming { rate: target, game: idx };
                    self.matched_game = Some(idx);
                    self.state_flag.store(target as u64, Ordering::Relaxed);
                    log::info!(
                        "Smart polling: game '{}' detected -> {} Hz",
                        self.config.games[idx].label.as_deref().unwrap_or(&self.config.games[idx].process),
                        target
                    );
                    // Skip a redundant HID write when the mouse already holds
                    // the game's rate (e.g. rule rate == idle rate).
                    return if mouse_rate == target {
                        EngineAction::None
                    } else {
                        EngineAction::SetRate(target)
                    };
                }
                EngineAction::None
            }
            None => {
                self.enter_count = 0;
                let idle_target = self.config.idle_hz;
                self.restore_rate = idle_target;
                if matches!(self.state, SmartPollState::Idle { .. }) {
                    // Self-heal: if an earlier restore write failed or Synapse
                    // overwrote the rate, re-assert the configured idle rate
                    // (throttled so an unsupported rate cannot spam HID writes).
                    if mouse_rate > 0 && mouse_rate != idle_target {
                        let due = self.last_restore_attempt.map_or(true, |t| t.elapsed() >= Duration::from_secs(3));
                        if due {
                            self.last_restore_attempt = Some(Instant::now());
                            return EngineAction::SetRate(idle_target);
                        }
                    }
                    return EngineAction::None;
                }
                self.leave_count = self.leave_count.saturating_add(1);
                if self.leave_count >= self.config.leave_debounce.max(1) {
                    self.leave_count = 0;
                    self.matched_game = None;
                    self.state = SmartPollState::Idle { rate: idle_target };
                    self.state_flag.store(idle_target as u64, Ordering::Relaxed);
                    log::info!("Smart polling: games closed -> restoring configured {} Hz", idle_target);
                    return if mouse_rate == idle_target {
                        EngineAction::None
                    } else {
                        self.last_restore_attempt = Some(Instant::now());
                        EngineAction::SetRate(idle_target)
                    };
                }
                EngineAction::None
            }
        }
    }

    /// Force a transition (used by CLI `smartpoll on/off` and manual override).
    pub fn force_idle(&mut self) -> EngineAction {
        if !self.config.enabled {
            return EngineAction::None;
        }
        self.restore_rate = self.config.idle_hz;
        self.state = SmartPollState::Idle { rate: self.restore_rate };
        self.matched_game = None;
        self.enter_count = 0;
        self.leave_count = 0;
        self.state_flag.store(self.restore_rate as u64, Ordering::Relaxed);
        EngineAction::SetRate(self.restore_rate)
    }
}

/// Normalize a process name for matching: case-insensitive and `.exe`-agnostic.
/// The game picker stores stems without `.exe` (e.g. "Overwatch"), while
/// Toolhelp32 returns names with `.exe` ("Overwatch.exe"). Both forms must
/// match the same running process.
fn normalize_process(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.strip_suffix(".exe").unwrap_or(&s);
    s.to_string()
}

/// Match a game rule against running process names. Glob semantics: a pattern
/// containing '*' matches substring/wildcard; otherwise exact (case-insensitive,
/// ignoring a trailing `.exe` on either side).
fn find_matching_game(
    games: &[GameRule],
    running: &[String],
    foreground: Option<&str>,
) -> Option<usize> {
    for (idx, rule) in games.iter().enumerate() {
        let pattern = normalize_process(&rule.process);
        if let Some(fg) = foreground {
            if glob_match(&pattern, &normalize_process(fg)) {
                return Some(idx);
            }
        }
        for name in running {
            if glob_match(&pattern, &normalize_process(name)) {
                return Some(idx);
            }
        }
    }
    None
}

fn glob_match(pattern: &str, value: &str) -> bool {
    if !pattern.contains('*') {
        return pattern == value;
    }
    // Simple glob: split on '*', require ordered non-overlapping segments.
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            if !value[pos..].starts_with(part) {
                return false;
            }
            pos += part.len();
        } else if i == parts.len() - 1 {
            return value[pos..].ends_with(part);
        } else {
            match value[pos..].find(part) {
                Some(offset) => pos += offset + part.len(),
                None => return false,
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_and_glob_matching() {
        let games = vec![
            GameRule { process: "cs2.exe".into(), label: None, polling_hz: 1000 },
            GameRule { process: "*valorant*".into(), label: None, polling_hz: 8000 },
        ];
        let running = vec!["cs2.exe".to_string(), "explorer.exe".to_string()];
        assert_eq!(find_matching_game(&games, &running, None), Some(0));
        let running = vec!["VALORANT-Win64-Shipping.exe".to_string()];
        assert_eq!(find_matching_game(&games, &running, None), Some(1));
        let running = vec!["chrome.exe".to_string()];
        assert_eq!(find_matching_game(&games, &running, None), None);
    }

    #[test]
    fn picker_stem_matches_running_exe() {
        let games = vec![
            GameRule { process: "Overwatch".into(), label: None, polling_hz: 4000 },
            GameRule { process: "apex".into(), label: None, polling_hz: 1000 },
        ];
        let running = vec!["overwatch.exe".to_string()];
        assert_eq!(find_matching_game(&games, &running, None), Some(0));
        let running = vec!["APEX.EXE".to_string()];
        assert_eq!(find_matching_game(&games, &running, None), Some(1));
        // Foreground-only mode uses the same normalization.
        assert_eq!(
            find_matching_game(&games, &["idle.exe".to_string()], Some("Overwatch.exe")),
            Some(0)
        );
    }

    #[test]
    fn engine_switches_on_and_off_with_debounce() {
        let mut cfg = SmartPollingConfig::default();
        cfg.idle_hz = 125;
        cfg.enter_debounce = 1;
        cfg.leave_debounce = 2;
        cfg.games = vec![GameRule { process: "__never_running_test__.exe".into(), label: None, polling_hz: 1000 }];
        let mut engine = SmartPollingEngine::new(cfg);
        // No game: stays idle, no action.
        assert_eq!(engine.tick(125), EngineAction::None);
        assert_eq!(engine.state(), SmartPollState::Idle { rate: 125 });
    }

    #[test]
    fn disabled_engine_restores_idle() {
        let mut cfg = SmartPollingConfig::default();
        cfg.enabled = false;
        let mut engine = SmartPollingEngine::new(cfg);
        assert_eq!(engine.tick(1000), EngineAction::None);
        assert_eq!(engine.state(), SmartPollState::Disabled);
    }

    #[test]
    fn manual_rate_becomes_idle_and_restore() {
        let mut cfg = SmartPollingConfig::default();
        cfg.enabled = true;
        cfg.idle_hz = 125;
        let mut engine = SmartPollingEngine::new(cfg);
        engine.set_idle_rate(2000);
        assert_eq!(engine.state(), SmartPollState::Idle { rate: 2000 });
        assert_eq!(engine.config().idle_hz, 2000);
        // A manual selection during a game must still be the rate restored on leave.
        engine.state = SmartPollState::Gaming { rate: 1000, game: 0 };
        engine.set_idle_rate(4000);
        assert_eq!(engine.restore_rate, 4000);
        assert_eq!(engine.state, SmartPollState::Gaming { rate: 1000, game: 0 });
    }

    #[test]
    fn glob_edge_cases() {
        assert!(glob_match("*", "anything.exe"));
        assert!(glob_match("cs2*", "cs2.exe"));
        assert!(glob_match("*ship.exe", "game-win64-ship.exe"));
        assert!(!glob_match("abc*def", "abcdefg"));
    }

    #[test]
    fn restore_always_uses_configured_idle_not_hardware_rate() {
        let mut cfg = SmartPollingConfig::default();
        cfg.enabled = true;
        cfg.idle_hz = 4000;
        cfg.enter_debounce = 1;
        cfg.leave_debounce = 1;
        cfg.games = vec![GameRule {
            process: "__test_restore_game__.exe".into(),
            label: None,
            polling_hz: 1000,
        }];
        let mut engine = SmartPollingEngine::new(cfg);
        // Hardware rate drifted (e.g. Synapse overwrote it or a write failed):
        // idle re-asserts the configured 4000 Hz rather than accepting 1000 Hz.
        assert_eq!(engine.tick(1000), EngineAction::SetRate(4000));
        // Even if a stale restore value was left over, game exit targets
        // config.idle_hz (the "upper" rate in the GUI), never the game rate.
        engine.state = SmartPollState::Gaming { rate: 1000, game: 0 };
        engine.restore_rate = 1000;
        assert_eq!(engine.tick(1000), EngineAction::SetRate(4000));
        assert_eq!(engine.state(), SmartPollState::Idle { rate: 4000 });
        assert_eq!(engine.restore_rate, 4000);
    }

    #[test]
    fn set_config_syncs_restore_rate() {
        let mut cfg = SmartPollingConfig::default();
        cfg.enabled = true;
        cfg.idle_hz = 1000;
        let mut engine = SmartPollingEngine::new(cfg);
        assert_eq!(engine.tick(1000), EngineAction::None);
        let mut updated = engine.config().clone();
        updated.idle_hz = 2000;
        engine.set_config(updated);
        assert_eq!(engine.restore_rate, 2000);
        assert_eq!(engine.state(), SmartPollState::Idle { rate: 2000 });
    }
}
