//! Local, on-demand diagnostics. No session payloads or settings contents.
use crate::{config::Config, hooks, log};
use std::fmt::Write as _;
use std::io::{Read, Seek, SeekFrom};

fn recent_log() -> String {
    let Some(path) = log::path() else {
        return String::new();
    };
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = file.seek(SeekFrom::Start(size.saturating_sub(64 * 1024)));
    let mut bytes = Vec::new();
    let _ = file.take(64 * 1024).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn problems(log: &str) -> Vec<&str> {
    log.lines()
        .rev()
        .filter(|line| matches!(line.split_whitespace().nth(2), Some("WARN" | "ERROR")))
        .take(3)
        .collect()
}

pub fn report(details: bool) -> String {
    let mut text = format!(
        "Sua Vez {} · {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS
    );
    let cfg = Config::load();
    let auto = if cfg.auto_connect == Some(true) {
        "On"
    } else {
        "Off"
    };
    let _ = writeln!(text, "Automatic connection · {auto}\n");
    for i in &hooks::INTEGRATIONS {
        let health = i.health();
        let pending = if cfg.restore.contains(&i.agent) {
            " (restore pending)"
        } else {
            ""
        };
        let _ = writeln!(text, "{} · {}{pending}", i.label(), health.label());
        if let hooks::Health::Error(error) = health {
            let _ = writeln!(text, "  {error}");
        }
        if details {
            if let Some(path) = i.settings_path() {
                let _ = writeln!(text, "  {}", path.display());
                let backup = hooks::backup_path(&path);
                if backup.exists() {
                    let _ = writeln!(text, "  Backup · {}", backup.display());
                }
            }
        }
    }
    text.push_str("\nRecent warnings and errors\n");
    let log = recent_log();
    let errors = problems(&log);
    if errors.is_empty() {
        text.push_str("None in the recent log.\n");
    }
    for error in errors {
        let _ = writeln!(text, "{}", error.chars().take(200).collect::<String>());
    }
    if details {
        if let Some(path) = log::path() {
            let _ = writeln!(text, "\nLog · {}", path.display());
        }
    }
    text
}

#[cfg(windows)]
pub fn show() {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from(report(false)),
            w!("Sua Vez diagnostics"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

#[cfg(target_os = "macos")]
pub fn show() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSApplication};
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("Sua Vez diagnostics"));
    alert.setInformativeText(&NSString::from_str(&report(false)));
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    let _ = alert.runModal();
    app.deactivate();
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_recent_problems_are_shown() {
        let log = "d t WARN old\nd t ERROR a\nd t INFO session WARN\nd t WARN b\nd t ERROR c";
        assert_eq!(
            super::problems(log),
            ["d t ERROR c", "d t WARN b", "d t ERROR a"]
        );
    }
}
