//! Connecting to coding agents: Sua Vez's entries in each agent's hooks config.
//!
//! | agent       | file                                                   |
//! |-------------|--------------------------------------------------------|
//! | Claude Code | `~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR`)    |
//! | Codex       | `~/.codex/hooks.json` (or `$CODEX_HOME`)               |
//! | Gemini CLI  | `~/.gemini/settings.json`                              |
//!
//! Devin has no entry of its own: it loads the hooks in Claude Code's settings
//! by default, so connecting Claude Code connects Devin too. The hook tells the
//! two apart by the `DEVIN_PROJECT_DIR` variable Devin sets.
//!
//! Every one of those files is the user's, so the edit is surgical: parse, add
//! or remove only the entries whose command is this app's `hook` subcommand,
//! and write it back with every other key where it was. A file that does not
//! parse is left alone rather than "repaired". Agents read hooks when a session
//! starts, so a change reaches new sessions, not ones already open.

use crate::agent::Agent;
#[cfg(windows)]
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

pub struct Integration {
    pub agent: Agent,
    /// The events to register, and the matcher each takes, if any.
    events: &'static [(&'static str, Option<&'static str>)],
    /// Hooks block the agent while they run. `suavez hook` takes milliseconds;
    /// this only bounds the damage if something goes badly wrong. In the
    /// agent's own unit.
    timeout: u64,
}

pub const INTEGRATIONS: [Integration; 3] = [
    Integration {
        agent: Agent::Claude,
        events: &[
            ("SessionStart", None),
            ("UserPromptSubmit", None),
            ("PostToolUse", Some("*")),
            ("PermissionRequest", Some("*")),
            ("Notification", None),
            ("Stop", None),
            ("SessionEnd", None),
        ],
        timeout: 10,
    },
    Integration {
        // No matchers: an omitted one matches every tool, and Codex's are
        // regular expressions, where a bare "*" would not parse.
        agent: Agent::Codex,
        events: &[
            ("SessionStart", None),
            ("UserPromptSubmit", None),
            ("PostToolUse", None),
            ("PermissionRequest", None),
            ("Stop", None),
            ("Interrupt", None),
            ("SessionEnd", None),
        ],
        // Seconds, and Codex caps SessionEnd and Interrupt at 3.
        timeout: 3,
    },
    Integration {
        agent: Agent::Gemini,
        events: &[
            ("SessionStart", None),
            ("BeforeAgent", None),
            ("AfterTool", Some("*")),
            ("Notification", None),
            ("AfterAgent", None),
            ("SessionEnd", None),
        ],
        // Gemini counts in milliseconds.
        timeout: 10_000,
    },
];

pub fn get(agent: Agent) -> Option<&'static Integration> {
    INTEGRATIONS.iter().find(|i| i.agent == agent)
}

fn home() -> Option<PathBuf> {
    let home = if cfg!(windows) {
        std::env::var_os("USERPROFILE")
    } else {
        std::env::var_os("HOME")
    }?;
    Some(PathBuf::from(home))
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// Where Devin keeps its own config, which is how we know it is installed.
fn devin_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA").map(|d| d.join("devin"))
    } else {
        home().map(|h| h.join(".config").join("devin"))
    }
}

impl Integration {
    /// The agent's config folder. Its existence is the sign the agent is
    /// installed.
    fn dir(&self) -> Option<PathBuf> {
        match self.agent {
            Agent::Claude => env_dir("CLAUDE_CONFIG_DIR").or_else(|| Some(home()?.join(".claude"))),
            Agent::Codex => env_dir("CODEX_HOME").or_else(|| Some(home()?.join(".codex"))),
            Agent::Gemini => Some(home()?.join(".gemini")),
            Agent::Devin => None,
        }
    }

    pub fn settings_path(&self) -> Option<PathBuf> {
        let file = match self.agent {
            Agent::Codex => "hooks.json",
            _ => "settings.json",
        };
        self.dir().map(|d| d.join(file))
    }

    /// Whether the agent looks installed. Claude Code's settings also serve
    /// Devin, so either one being there counts.
    pub fn available(&self) -> bool {
        let here = self.dir().map(|d| d.is_dir()).unwrap_or(false);
        here || (self.agent == Agent::Claude && devin_dir().map(|d| d.is_dir()).unwrap_or(false))
    }

    /// "Claude Code and Devin" where Devin rides along.
    pub fn label(&self) -> String {
        if self.agent == Agent::Claude && devin_dir().map(|d| d.is_dir()).unwrap_or(false) {
            "Claude Code and Devin".into()
        } else {
            self.agent.product().into()
        }
    }

    /// The command the agent runs. Forward slashes on Windows too: agents may
    /// run hooks through Git Bash, where backslashes are escapes, and Windows
    /// itself is happy with either. Claude Code's has no `--agent`, so Devin
    /// can share it and tell itself apart by environment.
    pub fn command(&self) -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        let exe = exe.to_string_lossy().replace('\\', "/");
        Some(self.command_for(&exe))
    }

    fn command_for(&self, exe: &str) -> String {
        match self.agent {
            // Codex can use either PowerShell or cmd.exe. Pass a single
            // UTF-16LE script argument so neither shell expands the path.
            #[cfg(windows)]
            Agent::Codex => {
                let script = format!("& '{}' hook --agent codex", exe.replace('\'', "''"));
                let bytes: Vec<_> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
                format!("{POWERSHELL}{}", STANDARD.encode(bytes))
            }
            Agent::Claude => format!("\"{exe}\" hook"),
            other => format!("\"{exe}\" hook --agent {}", other.slug()),
        }
    }

    pub fn is_installed(&self) -> bool {
        let Some(settings) = self.read().ok().flatten() else {
            return false;
        };
        has_ours(&settings)
    }

    /// If connected, but through a different copy of the binary (an upgrade to
    /// a new folder, a dev build swapped for the installed one) or with an
    /// older set of events, rewrite the entries for this one. Returns whether
    /// anything changed.
    pub fn repoint(&self) -> Result<bool, String> {
        if !self.is_installed() {
            return Ok(false);
        }
        let (Some(cmd), Some(settings)) = (self.command(), self.read()?) else {
            return Ok(false);
        };
        let mut wanted = settings.clone();
        with_ours(&mut wanted, Some(&cmd), self)?;
        if wanted == settings {
            return Ok(false);
        }
        self.write(&wanted).map(|()| true)
    }

    pub fn install(&self) -> Result<(), String> {
        let cmd = self
            .command()
            .ok_or("could not resolve the executable path")?;
        let mut settings = self.read()?.unwrap_or_else(|| json!({}));
        with_ours(&mut settings, Some(&cmd), self)?;
        self.write(&settings)
    }

    pub fn uninstall(&self) -> Result<(), String> {
        let Some(mut settings) = self.read()? else {
            return Ok(());
        };
        let before = settings.clone();
        with_ours(&mut settings, None, self)?;
        if settings == before {
            return Ok(());
        }
        self.write(&settings)
    }

    /// `Ok(None)` for no file yet, which is not an error: install creates it.
    fn read(&self) -> Result<Option<Value>, String> {
        let path = self
            .settings_path()
            .ok_or("no home directory in environment")?;
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("could not read {}: {e}", path.display())),
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        if text.trim().is_empty() {
            return Ok(None);
        }
        serde_json::from_str(text)
            .map(Some)
            .map_err(|e| format!("{} is not valid JSON ({e}); left it alone", path.display()))
    }

    fn write(&self, settings: &Value) -> Result<(), String> {
        let path = self
            .settings_path()
            .ok_or("no home directory in environment")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
        text.push('\n');
        let tmp = path.with_extension("json.suavez-tmp");
        std::fs::write(&tmp, text)
            .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("could not replace {}: {e}", path.display())
        })
    }
}

/// Every integration that is connected.
pub fn installed() -> Vec<&'static Integration> {
    INTEGRATIONS.iter().filter(|i| i.is_installed()).collect()
}

#[cfg(windows)]
const POWERSHELL: &str = "powershell.exe -NoProfile -NonInteractive -EncodedCommand ";

#[cfg(windows)]
fn decode_codex(encoded: &str) -> Option<String> {
    let bytes = STANDARD.decode(encoded).ok()?;
    let mut pairs = bytes.chunks_exact(2);
    let units: Vec<_> = pairs
        .by_ref()
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    if !pairs.remainder().is_empty() {
        return None;
    }
    let script = String::from_utf16(&units).ok()?;
    (script.starts_with("& '") && script.ends_with("' hook --agent codex")).then_some(script)
}

/// Match only the executable and arguments we write. A project or parent
/// directory named "suavez" does not make a different program our hook.
fn is_ours(hook: &Value) -> bool {
    if hook["type"] != "command" {
        return false;
    }
    let Some(command) = hook["command"].as_str() else {
        return false;
    };
    #[cfg(windows)]
    if let Some(encoded) = command.strip_prefix(POWERSHELL) {
        return decode_codex(encoded).as_deref().is_some_and(owns_command);
    }
    owns_command(command)
}

fn owns_command(command: &str) -> bool {
    let Some(exe) = [" hook", " hook --agent codex", " hook --agent gemini"]
        .iter()
        .find_map(|suffix| command.trim().strip_suffix(suffix))
    else {
        return false;
    };
    let exe = exe.strip_prefix("& ").unwrap_or(exe);
    let path = if let Some(inner) = exe.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        if inner.contains('"') {
            return false;
        }
        inner.to_owned()
    } else if let Some(inner) = exe.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        if inner.replace("''", "").contains('\'') {
            return false;
        }
        inner.replace("''", "'")
    } else {
        if exe != "suavez" && exe != "suavez.exe" {
            return false;
        }
        exe.to_owned()
    };
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if name == "suavez.exe" || name == "suavez" {
        return true;
    }
    // The portable Windows release carries its version in the filename.
    if let Some(version) = name
        .strip_prefix("suavez-")
        .and_then(|s| s.strip_suffix("-x64.exe"))
    {
        if version.split('.').count() == 3 && version.split('.').all(|s| s.parse::<u32>().is_ok()) {
            return true;
        }
    }
    std::env::current_exe().is_ok_and(|p| matches_copy(&path, &p))
}

fn matches_copy(stored: &str, current: &std::path::Path) -> bool {
    // A generic renamed binary only owns hooks at its exact path.
    let Some(name) = current.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let stored = stored.replace('\\', "/");
    current.to_string_lossy().replace('\\', "/") == stored
        || (name.to_ascii_lowercase().contains("suavez")
            && stored
                .rsplit('/')
                .next()
                .is_some_and(|n| n.eq_ignore_ascii_case(name)))
}

/// Even a single surviving event is enough to repair a partial installation.
fn has_ours(settings: &Value) -> bool {
    settings
        .get("hooks")
        .and_then(Value::as_object)
        .is_some_and(|events| {
            events
                .values()
                .filter_map(Value::as_array)
                .flatten()
                .any(group_has_ours)
        })
}

fn group_has_ours(group: &Value) -> bool {
    group
        .get("hooks")
        .and_then(Value::as_array)
        .map(|hs| hs.iter().any(is_ours))
        .unwrap_or(false)
}

/// Strip every entry of ours from every event, then, given a command, add one
/// fresh entry per event. Pure, so it can be tested against real-looking
/// settings.
fn with_ours(
    settings: &mut Value,
    cmd: Option<&str>,
    integration: &Integration,
) -> Result<(), String> {
    let root = settings
        .as_object_mut()
        .ok_or("the settings file is not a JSON object")?;
    let had_hooks = root.contains_key("hooks");
    if !had_hooks && cmd.is_none() {
        return Ok(());
    }
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    let hooks = hooks
        .as_object_mut()
        .ok_or("the settings file has a \"hooks\" that is not an object")?;

    // Every event, not just today's list: an event a newer version stopped
    // using still gets cleaned out.
    let was_empty = hooks.is_empty();
    hooks.retain(|_, groups| {
        let Some(groups) = groups.as_array_mut() else {
            return true;
        };
        let empty = groups.is_empty();
        groups.retain_mut(|group| {
            let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            if handlers.is_empty() {
                return true;
            }
            handlers.retain(|h| !is_ours(h));
            !handlers.is_empty()
        });
        empty || !groups.is_empty()
    });

    if let Some(cmd) = cmd {
        let mut handler = json!({
            "type": "command",
            "command": cmd,
            "timeout": integration.timeout,
        });
        if integration.agent == Agent::Codex {
            // Codex also uses the status message as the title in /hooks.
            handler["statusMessage"] = json!("Sua Vez");
        }
        for (event, matcher) in integration.events {
            let mut group = Map::new();
            if let Some(m) = matcher {
                group.insert("matcher".into(), json!(m));
            }
            group.insert("hooks".into(), json!([handler]));
            let groups = hooks.entry(*event).or_insert_with(|| json!([]));
            match groups.as_array_mut() {
                Some(a) => a.push(Value::Object(group)),
                None => return Err(format!("hooks.{event} is not a list; left it alone")),
            }
        }
    }

    // Leave no empty husks behind on the way out.
    if hooks.is_empty() && !was_empty {
        root.remove("hooks");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: &str = "\"C:/Apps/SuaVez/suavez.exe\" hook";
    fn claude() -> &'static Integration {
        get(Agent::Claude).unwrap()
    }
    fn ours(s: &mut Value, cmd: Option<&str>) -> Result<(), String> {
        with_ours(s, cmd, claude())
    }

    #[test]
    fn install_keeps_everything_else_in_place() {
        let mut s: Value = serde_json::from_str(
            r#"{"theme":"dark","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]},"model":"opus"}"#,
        )
        .unwrap();
        ours(&mut s, Some(CMD)).unwrap();

        let keys: Vec<&String> = s.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["theme", "hooks", "model"], "key order preserved");
        let stop = s["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2, "the user's own Stop hook survives");
        assert_eq!(stop[0]["hooks"][0]["command"], "say done");
        assert_eq!(stop[1]["hooks"][0]["command"], CMD);
        assert!(stop[1]["hooks"][0].get("statusMessage").is_none());
        assert_eq!(s["hooks"]["PostToolUse"][0]["matcher"], "*");
        assert_eq!(s["hooks"]["PermissionRequest"][0]["matcher"], "*");
        assert!(s["hooks"]["Stop"][1].get("matcher").is_none());
    }

    #[test]
    fn reinstall_replaces_rather_than_duplicates() {
        let mut s = json!({});
        ours(&mut s, Some("\"/old/place/suavez\" hook")).unwrap();
        ours(&mut s, Some(CMD)).unwrap();
        let stop = s["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 1);
        assert_eq!(stop[0]["hooks"][0]["command"], CMD);
    }

    #[test]
    fn events_dropped_by_a_newer_version_are_cleaned_too() {
        let mut s =
            json!({"hooks": {"OldEvent": [{"hooks": [{"type": "command", "command": CMD}]}]}});
        ours(&mut s, None).unwrap();
        assert_eq!(s, json!({}));
    }

    #[test]
    fn uninstall_leaves_no_trace_but_keeps_the_users_hooks() {
        let mut s = json!({"theme": "dark"});
        ours(&mut s, Some(CMD)).unwrap();
        ours(&mut s, None).unwrap();
        assert_eq!(s, json!({"theme": "dark"}));

        let mut s = json!({"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": "say done"},
            {"type": "command", "command": CMD}
        ]}]}});
        ours(&mut s, None).unwrap();
        assert_eq!(
            s,
            json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "say done"}]}]}})
        );
    }

    #[test]
    fn each_agent_gets_its_own_events_and_units() {
        let codex = get(Agent::Codex).unwrap();
        let mut s = json!({});
        with_ours(&mut s, Some("\"/x/suavez\" hook --agent codex"), codex).unwrap();
        assert_eq!(s["hooks"]["Stop"][0]["hooks"][0]["timeout"], 3);
        assert!(s["hooks"]["PostToolUse"][0].get("matcher").is_none());
        for (event, _) in codex.events {
            assert_eq!(s["hooks"][event][0]["hooks"][0]["statusMessage"], "Sua Vez");
        }

        let gemini = get(Agent::Gemini).unwrap();
        let mut s = json!({});
        with_ours(&mut s, Some("\"/x/suavez\" hook --agent gemini"), gemini).unwrap();
        assert_eq!(s["hooks"]["AfterAgent"][0]["hooks"][0]["timeout"], 10_000);
        assert!(s["hooks"]["AfterAgent"][0]["hooks"][0]
            .get("statusMessage")
            .is_none());
        assert!(s["hooks"].get("Stop").is_none());
        with_ours(&mut s, None, gemini).unwrap();
        assert_eq!(s, json!({}), "--agent commands are recognised as ours");
    }

    #[test]
    fn codex_upgrade_names_existing_hooks_once_and_keeps_other_handlers() {
        let codex = get(Agent::Codex).unwrap();
        let cmd = codex.command_for("C:/Program Files/Sua Vez/suavez.exe");
        let other = json!({"type": "command", "command": "check", "statusMessage": "Check"});
        let mut s = json!({"hooks": {"PermissionRequest": [{"hooks": [
            other,
            {"type": "command", "command": "\"C:/old/suavez.exe\" hook --agent codex", "timeout": 3}
        ]}]}});
        with_ours(&mut s, Some(&cmd), codex).unwrap();
        let groups = s["hooks"]["PermissionRequest"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0]["hooks"], json!([other]));
        assert_eq!(groups[1]["hooks"][0]["command"], cmd);
        assert_eq!(groups[1]["hooks"][0]["statusMessage"], "Sua Vez");

        let upgraded = s.clone();
        with_ours(&mut s, Some(&cmd), codex).unwrap();
        assert_eq!(s, upgraded);
    }

    #[cfg(windows)]
    #[test]
    fn codex_invokes_quoted_paths_in_powershell() {
        let codex = get(Agent::Codex).unwrap();
        let cmd = codex.command_for("C:/Joe's Apps/$tools/suavez.exe");
        assert!(is_ours(&json!({"type":"command", "command":cmd})));
        assert_eq!(
            decode_codex(cmd.strip_prefix(POWERSHELL).unwrap()).unwrap(),
            "& 'C:/Joe''s Apps/$tools/suavez.exe' hook --agent codex"
        );
    }

    #[test]
    fn moved_copies_must_have_a_matching_suavez_name() {
        let current = std::path::Path::new("/new/my-suavez.exe");
        assert!(matches_copy("/old/my-suavez.exe", current));
        assert!(!matches_copy("/old/other-suavez.exe", current));
        let generic = std::path::Path::new("/new/tool.exe");
        assert!(matches_copy("/new/tool.exe", generic));
        assert!(!matches_copy("/old/tool.exe", generic));
    }

    #[test]
    fn leave_unrelated_programs_and_empty_groups_alone() {
        let original = json!({"hooks": {
            "Unused": [],
            "Stop": [{"hooks": []}, {"hooks": [
                {"type":"command", "command":"python C:/projects/suavez/tools/report.py hook"},
                {"type":"command", "command":"\"/x/suavez-helper\" hook --agent codex"},
                {"type":"command", "command":"echo \"/x/suavez\" hook"},
                {"type":"command", "command":"\"/x/suavez\" hook --agent codex && echo done"}
            ]}]
        }});
        assert!(!has_ours(&original));
        let mut s = original.clone();
        ours(&mut s, Some(CMD)).unwrap();
        ours(&mut s, None).unwrap();
        assert_eq!(s, original);
        for cmd in [
            "& 'C:/Joe''s Apps/suavez.exe' hook --agent codex",
            "\"C:/apps/suavez-0.0.3-x64.exe\" hook",
        ] {
            assert!(is_ours(&json!({"type":"command", "command":cmd})));
        }
    }

    #[test]
    fn any_remaining_event_can_be_repaired() {
        let i = get(Agent::Codex).unwrap();
        let cmd = i.command_for("C:/apps/suavez.exe");
        let mut original = json!({});
        with_ours(&mut original, Some(&cmd), i).unwrap();
        for (event, _) in i.events {
            let mut s = original.clone();
            s["hooks"].as_object_mut().unwrap().remove(*event);
            assert!(has_ours(&s));
            with_ours(&mut s, Some(&cmd), i).unwrap();
            assert_eq!(s, original);
        }
    }

    #[test]
    fn refuses_shapes_it_does_not_understand() {
        assert!(ours(&mut json!([]), Some(CMD)).is_err());
        assert!(ours(&mut json!({"hooks": 3}), Some(CMD)).is_err());
        assert!(ours(&mut json!({"hooks": {"Stop": {}}}), Some(CMD)).is_err());
    }
}
