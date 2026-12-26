use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn isolated(cmd: &mut Command, home: &Path) {
    cmd.env("HOME", home)
        .env("APPDATA", home)
        .env("USERPROFILE", home)
        .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
        .env("CODEX_HOME", home.join(".codex"));
}

#[test]
fn partial_uninstall_only_keeps_failed_restores() {
    let home = std::env::temp_dir().join(format!("suavez-uninstall-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let config = home.join(if cfg!(windows) {
        "SuaVez"
    } else {
        "Library/Application Support/SuaVez"
    });
    fs::create_dir_all(&config).unwrap();
    let path = config.join("config.json");
    fs::write(&path, r#"{"restore":["codex","gemini"]}"#).unwrap();
    fs::create_dir(home.join(".gemini")).unwrap();
    fs::write(home.join(".gemini/settings.json"), "{").unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_suavez"));
    isolated(&mut cmd, &home);
    assert_eq!(
        cmd.arg("uninstall").output().unwrap().status.code(),
        Some(1)
    );
    let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved["restore"], json!(["gemini"]));
    fs::remove_dir_all(home).unwrap();
}

#[cfg(windows)]
#[test]
fn codex_command_accepts_stdin_in_both_windows_shells() {
    use std::{io::Write, process::Stdio};
    let home = std::env::temp_dir().join(format!("Joe's $tools suavez-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let exe = home.join("suavez.exe");
    fs::copy(env!("CARGO_BIN_EXE_suavez"), &exe).unwrap();
    let mut install = Command::new(exe);
    isolated(&mut install, &home);
    assert!(install
        .args(["install", "codex"])
        .status()
        .unwrap()
        .success());
    let settings: Value =
        serde_json::from_slice(&fs::read(home.join(".codex/hooks.json")).unwrap()).unwrap();
    let hook = settings["hooks"]["Stop"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    for (shell, args, id) in [
        ("cmd.exe", &["/D", "/C"][..], "cmd"),
        ("powershell.exe", &["-NoProfile", "-Command"][..], "ps"),
    ] {
        let mut cmd = Command::new(shell);
        isolated(&mut cmd, &home);
        let mut child = cmd
            .args(args)
            .arg(hook)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let event = json!({"session_id":id,"hook_event_name":"Stop"});
        child
            .stdin
            .take()
            .unwrap()
            .write_all(event.to_string().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            json!({})
        );
        assert!(home
            .join(format!("SuaVez/sessions/codex.{id}.json"))
            .exists());
    }
    fs::remove_dir_all(home).unwrap();
}
