//! Exercise the shipped CLI with isolated agent and app folders.
use serde_json::{json, Value};
use std::{fs, process::Command};

#[test]
fn repair_only_changes_incomplete_connections() {
    let root = std::env::temp_dir().join(format!("suavez-cli-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let codex = root.join(".codex");
    let claude = root.join(".claude");
    fs::create_dir(&codex).unwrap();
    fs::create_dir(&claude).unwrap();
    let run = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_suavez"))
            .env("HOME", &root)
            .env("USERPROFILE", &root)
            .env("APPDATA", &root)
            .env("CODEX_HOME", &codex)
            .env("CLAUDE_CONFIG_DIR", &claude)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    let path = codex.join("hooks.json");
    let backup = codex.join("hooks.json.suavez.bak");
    let read = || serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
    let other = json!({"type":"command","command":"python /projects/suavez/report.py hook"});
    let original = json!({"hooks":{"Stop":[{"hooks":[other]}]}});
    fs::write(&path, original.to_string()).unwrap();

    run(&["install", "codex"]);
    let full = read();
    assert_eq!(full["hooks"]["Stop"][0]["hooks"][0], other);
    let mut missing = full.clone();
    missing["hooks"]
        .as_object_mut()
        .unwrap()
        .remove("SessionEnd");
    fs::write(&path, missing.to_string()).unwrap();
    run(&["repair"]);
    assert_eq!(read(), full);
    run(&["repair", "codex"]);
    assert_eq!(fs::read_to_string(&backup).unwrap(), missing.to_string());
    assert!(!claude.join("settings.json").exists());
    run(&["uninstall", "codex"]);
    run(&["repair"]);
    assert_eq!(read(), original);
    fs::remove_file(path).unwrap();
    fs::remove_file(backup).unwrap();
    fs::remove_dir(codex).unwrap();
    fs::remove_dir(claude).unwrap();
    fs::remove_dir(root).unwrap();
}
