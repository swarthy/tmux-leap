#![allow(dead_code)]

use std::{
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

use tempfile::TempDir;
use tmux_leap::tmux::Tmux;

static NEXT_SOCKET: AtomicUsize = AtomicUsize::new(0);

pub fn tmux_binary() -> String {
    std::env::var("TMUX_BIN").unwrap_or_else(|_| "tmux".to_owned())
}

pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn release_archive(version: &str, binary: &str) -> TempDir {
    let directory = tempfile::tempdir().expect("create release directory");
    let release = directory.path().join(format!("v{version}"));
    let staging = directory.path().join("staging");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::create_dir(&staging).unwrap();
    std::fs::copy(binary, staging.join("tmux-leap")).unwrap();

    let archive = format!("tmux-leap-v{version}-x86_64-unknown-linux-gnu.tar.gz");
    let status = Command::new("tar")
        .arg("-czf")
        .arg(release.join(&archive))
        .arg("-C")
        .arg(&staging)
        .arg("tmux-leap")
        .status()
        .expect("create release archive");
    assert!(status.success());
    let checksum = Command::new("sha256sum")
        .arg(&archive)
        .current_dir(&release)
        .output()
        .expect("checksum release archive");
    assert!(checksum.status.success());
    std::fs::write(release.join(format!("{archive}.sha256")), checksum.stdout).unwrap();
    directory
}

pub struct TmuxServer {
    pub socket: String,
    pub directory: TempDir,
}

impl TmuxServer {
    pub fn new() -> Self {
        let id = NEXT_SOCKET.fetch_add(1, Ordering::Relaxed);
        Self {
            socket: format!("tmux-leap-{}-{id}", std::process::id()),
            directory: tempfile::tempdir().expect("create test directory"),
        }
    }

    pub fn output(&self, arguments: &[&str]) -> Output {
        Command::new(tmux_binary())
            .arg("-L")
            .arg(&self.socket)
            .args(arguments)
            .output()
            .expect("run tmux")
    }

    pub fn run(&self, arguments: &[&str]) -> String {
        let output = self.output(arguments);
        assert!(
            output.status.success(),
            "tmux {arguments:?} failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("UTF-8 tmux output")
    }

    pub fn client(&self) -> Tmux {
        Tmux::with_socket(tmux_binary(), &self.socket)
    }

    pub fn start(&self, content: &str, marker: &str, width: u16, height: u16) -> String {
        self.run(&[
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-x",
            &width.to_string(),
            "-y",
            &height.to_string(),
            "sleep 300",
        ]);
        self.run(&["set-option", "-g", "status", "off"]);
        self.run(&["set-option", "-g", "mode-keys", "vi"]);
        self.run(&["set-option", "-g", "set-clipboard", "off"]);
        self.run(&[
            "resize-window",
            "-x",
            &width.to_string(),
            "-y",
            &height.to_string(),
        ]);
        let pane = self.run(&["display-message", "-p", "#{pane_id}"]);
        let pane = pane.trim().to_owned();
        self.respawn(&pane, content, marker);
        pane
    }

    pub fn respawn(&self, pane: &str, content: &str, marker: &str) {
        let path = self.directory.path().join(format!(
            "content-{}",
            NEXT_SOCKET.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, content).expect("write pane content");
        self.run(&[
            "respawn-pane",
            "-k",
            "-t",
            pane,
            &format!(
                "cat {}; exec sleep 300",
                shell_quote(path.to_str().unwrap())
            ),
        ]);
        self.wait_for_capture(pane, marker);
    }

    pub fn wait_for_capture(&self, pane: &str, marker: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let output = self.output(&["capture-pane", "-p", "-t", pane]);
            if output.status.success() && String::from_utf8_lossy(&output.stdout).contains(marker) {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {marker:?} in pane {pane}: {}",
                    String::from_utf8_lossy(&output.stdout)
                );
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    pub fn copy_mode(&self, pane: &str) {
        self.run(&["copy-mode", "-t", pane]);
    }

    pub fn text_under_cursor(&self, pane: &str) -> String {
        self.run(&["send-keys", "-X", "-t", pane, "copy-end-of-line"]);
        self.run(&["show-buffer"]).trim_end_matches('\n').to_owned()
    }
}

impl Drop for TmuxServer {
    fn drop(&mut self) {
        let _ = self.output(&["kill-server"]);
    }
}
