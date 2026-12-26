//! Persisted settings, as JSON in `%APPDATA%\SuaVez\config.json` on Windows and
//! `~/Library/Application Support/SuaVez/config.json` on macOS.
//!
//! The same directory holds `sessions/`, where hook processes leave one small
//! file per Claude Code session (see `session.rs`), plus the log and, on macOS,
//! the instance socket.

use crate::agent::Agent;
use crate::log::{lerror, linfo};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Notify when Claude finishes a turn.
    pub notify_done: bool,
    /// Notify when Claude is blocked on a permission prompt or a question.
    pub notify_needs_you: bool,
    /// A turn shorter than this does not notify when it ends. You were almost
    /// certainly still looking at it, and a toast per quick reply is noise.
    pub min_turn_seconds: u64,
    /// A permission prompt answered within this many seconds does not notify
    /// either, for the same reason.
    pub grace_seconds: u64,
    /// No notification while the session's terminal is the app in front: you
    /// are looking at it. The bubble still turns.
    pub quiet_when_focused: bool,
    /// No notification for sessions inside Claude Desktop, which notifies for
    /// them itself. The bubble still turns.
    pub quiet_in_claude_desktop: bool,
    /// Sessions that have not reported anything for this long are dropped.
    /// Covers a terminal closed without Claude Code getting to say goodbye.
    pub stale_hours: u64,
    /// From before Sua Vez knew other agents: true meant Claude Code had been
    /// offered. Read for that, folded into `offered`.
    pub hooks_offered: bool,
    /// Every agent already considered, including unchecked and skipped ones.
    pub offered: Vec<Agent>,
    /// None until the first decision. Some(false) includes an explicit Skip.
    pub auto_connect: Option<bool>,
    /// Connections removed temporarily by a package manager during an upgrade.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub restore: Vec<Agent>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            notify_done: true,
            notify_needs_you: true,
            min_turn_seconds: 30,
            grace_seconds: 8,
            quiet_when_focused: true,
            quiet_in_claude_desktop: true,
            stale_hours: 8,
            hooks_offered: false,
            offered: Vec::new(),
            auto_connect: None,
            restore: Vec::new(),
        }
    }
}

impl Config {
    #[cfg(windows)]
    pub fn dir() -> Option<PathBuf> {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("SuaVez"))
    }

    #[cfg(target_os = "macos")]
    pub fn dir() -> Option<PathBuf> {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library/Application Support/SuaVez"))
    }

    pub fn path() -> Option<PathBuf> {
        Self::dir().map(|d| d.join("config.json"))
    }

    pub fn modified() -> Option<std::time::SystemTime> {
        std::fs::metadata(Self::path()?).ok()?.modified().ok()
    }

    /// `None` for missing or unparsable, so an editor caught mid-save changes
    /// nothing.
    pub fn reload() -> Option<Self> {
        Self::parse(&std::fs::read_to_string(Self::path()?).ok()?).ok()
    }

    fn parse(text: &str) -> Result<Self, serde_json::Error> {
        // Notepad and PowerShell both like to write a BOM; serde_json does not.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        serde_json::from_str::<Config>(text).map(Config::sanitised)
    }

    /// Never fails: a missing or corrupt file yields defaults.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            linfo!("no config at {}; using defaults", path.display());
            return Self::default();
        };
        match Self::parse(&text) {
            Ok(c) => c,
            Err(e) => {
                lerror!(
                    "config at {} is unreadable ({e}); using defaults",
                    path.display()
                );
                Self::default()
            }
        }
    }

    /// Temp file + rename, so an interrupted save never leaves half a file.
    pub fn save(&self) -> std::io::Result<()> {
        let (Some(dir), Some(path)) = (Self::dir(), Self::path()) else {
            return Err(std::io::Error::other("no config directory in environment"));
        };
        std::fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &path)
    }

    pub fn needs_setup(&self, connected: &[Agent]) -> bool {
        self.auto_connect.is_none()
            && self.offered.is_empty()
            && connected.is_empty()
            && self.restore.is_empty()
    }

    /// Remember skipped agents too. Switching on automatic connection later
    /// applies only to agents detected from then on.
    pub fn finish_setup(&mut self, detected: &[Agent], auto_connect: bool) {
        self.auto_connect = Some(auto_connect);
        for agent in detected {
            if !self.offered.contains(agent) {
                self.offered.push(*agent);
            }
        }
    }

    pub fn discover(&mut self, detected: &[Agent], startup: bool) -> Vec<Agent> {
        let mut connect = Vec::new();
        for &agent in detected {
            let new = !self.offered.contains(&agent);
            if new {
                self.offered.push(agent);
            }
            // A running tray may see the package manager's config write. Only
            // the next launch may restore hooks for the replacement binary.
            let should_connect = if self.restore.contains(&agent) {
                startup
            } else {
                new && self.auto_connect == Some(true)
            };
            if should_connect {
                connect.push(agent);
            }
        }
        connect
    }

    /// Only retire a pending restore once the settings write has succeeded.
    pub fn restored(&mut self, agent: Agent) {
        self.restore.retain(|a| *a != agent);
    }

    pub fn sanitised(mut self) -> Self {
        self.min_turn_seconds = self.min_turn_seconds.min(3600);
        self.grace_seconds = self.grace_seconds.min(600);
        self.stale_hours = self.stale_hours.clamp(1, 7 * 24);
        if self.hooks_offered && !self.offered.contains(&Agent::Claude) {
            self.offered.push(Agent::Claude);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerates_bom_and_missing_fields() {
        let c = Config::parse("\u{feff}{\"notifyDone\": false}").unwrap();
        assert!(!c.notify_done);
        assert!(c.notify_needs_you);
        assert_eq!(c.min_turn_seconds, 30);
    }

    #[test]
    fn the_old_claude_only_flag_carries_over() {
        let c = Config::parse(r#"{"hooksOffered": true}"#).unwrap();
        assert_eq!(c.offered, vec![Agent::Claude]);
        let c = Config::parse(r#"{"offered": ["codex"]}"#).unwrap();
        assert_eq!(c.offered, vec![Agent::Codex]);
    }

    #[test]
    fn skip_survives_a_restart_even_without_agents() {
        let mut cfg = Config::default();
        assert!(cfg.needs_setup(&[]));
        cfg.finish_setup(&[], false);
        let mut loaded = Config::parse(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert!(!loaded.needs_setup(&[]));
        assert!(loaded.discover(&[Agent::Codex], false).is_empty());
    }

    #[test]
    fn automatic_connection_only_picks_up_future_agents_once() {
        use Agent::*;
        let mut cfg = Config::default();
        cfg.finish_setup(&[Claude], false);
        assert!(cfg.discover(&[Claude, Codex], false).is_empty());
        cfg.auto_connect = Some(true);
        let all = [Claude, Codex, Gemini];
        assert_eq!(cfg.discover(&all, false), [Gemini]);
        assert!(cfg.discover(&all, false).is_empty());
    }

    #[test]
    fn running_discovery_defers_even_new_pending_restores() {
        let mut cfg = Config {
            auto_connect: Some(true),
            restore: vec![Agent::Codex],
            ..Config::default()
        };
        let detected = [Agent::Codex, Agent::Gemini];
        assert_eq!(cfg.discover(&detected, false), [Agent::Gemini]);
        assert_eq!(cfg.discover(&detected, true), [Agent::Codex]);
    }

    #[test]
    fn upgrade_restores_only_previously_connected_agents() {
        use Agent::*;
        let mut cfg = Config::parse(r#"{"offered":["claude","codex"]}"#).unwrap();
        assert!(!cfg.needs_setup(&[]));
        assert!(!Config::default().needs_setup(&[Codex]));
        cfg.restore = vec![Codex];
        let mut cfg = Config::parse(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert!(cfg.discover(&[Claude], false).is_empty());
        assert!(cfg.discover(&[Claude, Codex], false).is_empty());
        assert_eq!(cfg.discover(&[Claude, Codex], true), [Codex]);
        // An unsuccessful write must survive a save and another launch.
        let mut cfg = Config::parse(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(cfg.discover(&[Claude, Codex], true), [Codex]);
        cfg.restored(Codex);
        assert!(cfg.discover(&[Claude, Codex], true).is_empty());
        assert!(cfg.restore.is_empty());
        assert!(cfg.discover(&[Claude, Codex], false).is_empty());
    }

    #[test]
    fn clamps_nonsense() {
        let c = Config::parse(r#"{"staleHours": 0, "graceSeconds": 99999}"#).unwrap();
        assert_eq!(c.stale_hours, 1);
        assert_eq!(c.grace_seconds, 600);
    }
}
