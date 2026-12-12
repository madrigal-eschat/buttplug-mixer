use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_buttplug-mixer");

#[test]
fn binary_prints_its_version() {
    let output = Command::new(BIN).arg("--version").output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("buttplug-mixer {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn binary_rejects_unknown_arguments() {
    let output = Command::new(BIN).arg("--frobnicate").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
}

/// Starts `--headless` with `home` as HOME, waits until it listens, sends
/// `signal`, and returns the exit status and everything it wrote to stderr.
fn headless_until(signal: &str, home: &std::path::Path) -> (std::process::ExitStatus, String) {
    use std::io::{BufRead, BufReader, Read};
    let mut child = Command::new(BIN)
        .args(["--headless", "--listen", "127.0.0.1:0"])
        .args(["--upstream", "ws://127.0.0.1:1"])
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut seen = String::new();
    while !seen.contains("listening on") {
        stderr.read_line(&mut seen).unwrap();
    }
    let killed = Command::new("kill")
        .args([signal, &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    stderr.read_to_string(&mut seen).unwrap();
    (child.wait().unwrap(), seen)
}

#[test]
fn headless_runs_until_interrupted() {
    let home = tempfile::tempdir().unwrap();
    let (status, stderr) = headless_until("-INT", home.path());
    assert!(status.success(), "{status:?}: {stderr}");
    assert!(stderr.contains("upstream: connecting"), "{stderr}");
}

#[test]
fn headless_stops_on_sigterm() {
    let home = tempfile::tempdir().unwrap();
    let (status, stderr) = headless_until("-TERM", home.path());
    assert!(status.success(), "{status:?}: {stderr}");
}

#[test]
fn headless_reads_the_config_under_home() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".config/buttplug-mixer");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "listen = [").unwrap();
    let output = Command::new(BIN)
        .arg("--headless")
        .env("HOME", home.path())
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.starts_with("buttplug-mixer: cannot parse"),
        "{stderr}"
    );
}
