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

#[test]
fn tui_without_a_terminal_suggests_headless() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(BIN)
        .env("HOME", home.path())
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("needs a terminal"), "{stderr}");
    assert!(stderr.contains("--headless"), "{stderr}");
}

/// The built binary on a pseudo-terminal, with what it draws.
struct OnTerminal {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    screen: std::sync::mpsc::Receiver<Vec<u8>>,
    seen: Vec<u8>,
}

impl OnTerminal {
    fn spawn(home: &std::path::Path) -> OnTerminal {
        use portable_pty::{CommandBuilder, PtySize, native_pty_system};
        use std::io::Read;
        let pty = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new(BIN);
        cmd.args(["--listen", "127.0.0.1:0", "--upstream", "ws://127.0.0.1:1"]);
        cmd.env("HOME", home);
        cmd.env_remove("XDG_CONFIG_HOME");
        let child = pty.slave.spawn_command(cmd).unwrap();
        drop(pty.slave);
        // Read on a thread, so the child never blocks on a full pty.
        let mut reader = pty.master.try_clone_reader().unwrap();
        let (tx, screen) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                let _ = tx.send(buf[..n].to_vec());
            }
        });
        OnTerminal {
            child,
            master: pty.master,
            screen,
            seen: Vec::new(),
        }
    }

    /// Waits until the output contains `word`. Blank cells are cursor
    /// moves, so look for one word at a time.
    fn wait_for(&mut self, word: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !String::from_utf8_lossy(&self.seen).contains(word) {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match self.screen.recv_timeout(left) {
                Ok(bytes) => self.seen.extend(bytes),
                Err(_) => panic!("no {word:?} in {}", String::from_utf8_lossy(&self.seen)),
            }
        }
    }

    fn press(&mut self, keys: &[u8]) {
        use std::io::Write;
        self.master.take_writer().unwrap().write_all(keys).unwrap();
    }

    /// The exit status, killing the child if it has not exited in time.
    fn exit(&mut self) -> portable_pty::ExitStatus {
        for _ in 0..200 {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        self.child.kill().unwrap();
        panic!("still running: {}", String::from_utf8_lossy(&self.seen));
    }
}

#[test]
fn tui_quits_on_q_in_a_terminal() {
    let home = tempfile::tempdir().unwrap();
    let mut tui = OnTerminal::spawn(home.path());
    tui.wait_for("waiting");
    tui.wait_for("upstream:");
    tui.press(b"q");
    assert!(tui.exit().success());
}

#[test]
fn tui_reports_a_broken_config_before_starting() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".config/buttplug-mixer");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "listen = [").unwrap();
    let mut tui = OnTerminal::spawn(home.path());
    tui.wait_for("parse");
    assert_eq!(tui.exit().exit_code(), 1);
}
