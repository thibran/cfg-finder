//! Integration tests for validation and edge cases (cfg add, default command).
//! Run the binary and assert exit codes and stderr; use temp dir for config isolation.

use std::process::Command;

fn cfg_bin() -> &'static str {
    option_env!("CARGO_BIN_EXE_cfg")
        .expect("CARGO_BIN_EXE_cfg not set; run tests via `cargo test`")
}

#[test]
fn add_rejects_nonexistent_path() {
    let out = Command::new(cfg_bin())
        .args(["add", "somebin", "/nonexistent/path/for/cfg/finder"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("path does not exist") || stderr.contains("error:"), "stderr: {}", stderr);
}

#[test]
fn add_rejects_whitespace_bin() {
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("file");
    std::fs::write(&existing, "").unwrap();
    let out = Command::new(cfg_bin())
        .args(["add", " ", existing.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("BIN") && (stderr.contains("empty") || stderr.contains("whitespace")), "stderr: {}", stderr);
}

#[test]
fn add_rejects_whitespace_path() {
    let out = Command::new(cfg_bin())
        .args(["add", "somebin", " "])
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("PATH") && (stderr.contains("empty") || stderr.contains("whitespace")), "stderr: {}", stderr);
}

#[test]
fn open_rejects_whitespace_bin() {
    let out = Command::new(cfg_bin())
        .args([" "])
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("BIN") && (stderr.contains("empty") || stderr.contains("whitespace")), "stderr: {}", stderr);
}

#[test]
fn open_rejects_whitespace_substring() {
    let out = Command::new(cfg_bin())
        .args(["fd", " "])
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("SUBSTRING") && (stderr.contains("empty") || stderr.contains("whitespace")), "stderr: {}", stderr);
}

#[test]
fn add_accepts_existing_path() {
    let dir = tempfile::tempdir().unwrap();
    let config_home = dir.path().to_path_buf();
    let config_dir = config_home.join("cfg-finder");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("cfg-finder.toml"), "").unwrap();
    let existing = dir.path().join("some-config");
    std::fs::write(&existing, "").unwrap();

    let mut cmd = Command::new(cfg_bin());
    cmd.env("XDG_CONFIG_HOME", &config_home);
    if std::env::consts::OS == "windows" {
        cmd.env("APPDATA", &config_home);
    }
    let out = cmd
        .args(["add", "testbin_accept", existing.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let content = std::fs::read_to_string(config_dir.join("cfg-finder.toml")).unwrap();
    assert!(content.contains("[tools.testbin_accept]") && content.contains("paths"), "config: {}", content);
}
