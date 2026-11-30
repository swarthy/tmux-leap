#![cfg(unix)]

mod common;

use std::{
    io::Write,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use common::{TmuxServer, shell_quote, tmux_binary};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

struct AttachedSession {
    server: TmuxServer,
    pane: String,
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    output: Arc<Mutex<Vec<u8>>>,
}

impl AttachedSession {
    fn spawn(content: &str, marker: &str) -> Self {
        Self::spawn_with_options(content, marker, env!("CARGO_BIN_EXE_tmux-leap"), None)
    }

    fn spawn_with_options(
        content: &str,
        marker: &str,
        binary: &str,
        release_base_url: Option<&str>,
    ) -> Self {
        let server = TmuxServer::new();
        let config = server.directory.path().join("tmux.conf");
        let plugin = format!("{}/tmux-leap.tmux", env!("CARGO_MANIFEST_DIR"));
        std::fs::write(
            &config,
            format!(
                "set -g status off\nset -g mode-keys vi\nset -g set-clipboard off\nbind-key -T copy-mode-vi v send-keys -X begin-selection\nbind-key -T copy-mode-vi y send-keys -X copy-selection-and-cancel\nrun-shell {}\n",
                shell_quote(&plugin)
            ),
        )
        .unwrap();
        let content_path = server.directory.path().join("content");
        std::fs::write(&content_path, content).unwrap();
        let shell_command = format!(
            "cat {}; exec sleep 300",
            shell_quote(content_path.to_str().unwrap())
        );

        let pty = native_pty_system()
            .openpty(PtySize {
                rows: 8,
                cols: 40,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut command = CommandBuilder::new(tmux_binary());
        command.args([
            "-L",
            &server.socket,
            "-f",
            config.to_str().unwrap(),
            "new-session",
            &shell_command,
        ]);
        command.env("TERM", "xterm-256color");
        command.env("TMUX", "");
        command.env("TMUX_LEAP_BIN", binary);
        command.env("TMUX_LEAP_TMUX_BIN", tmux_binary());
        if let Some(release_base_url) = release_base_url {
            command.env("TMUX_LEAP_RELEASE_BASE_URL", release_base_url);
        }
        let child = pty.slave.spawn_command(command).unwrap();
        drop(pty.slave);

        let master = pty.master;
        let writer = master.take_writer().unwrap();
        let mut reader = master.try_clone_reader().unwrap();
        let output = Arc::new(Mutex::new(Vec::new()));
        let reader_output = Arc::clone(&output);
        thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => reader_output
                        .lock()
                        .unwrap()
                        .extend_from_slice(&buffer[..count]),
                }
            }
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let pane = loop {
            let result = server.output(&["display-message", "-p", "#{pane_id}"]);
            if result.status.success() {
                break String::from_utf8(result.stdout).unwrap().trim().to_owned();
            }
            if Instant::now() >= deadline {
                panic!("tmux client did not start");
            }
            thread::sleep(Duration::from_millis(25));
        };
        server.wait_for_capture(&pane, marker);
        Self {
            server,
            pane,
            child,
            master,
            writer,
            output,
        }
    }

    fn send(&mut self, input: &str) {
        self.writer.write_all(input.as_bytes()).unwrap();
        self.writer.flush().unwrap();
    }

    fn clear_output(&self) {
        self.output.lock().unwrap().clear();
    }

    fn wait_for_output(&self, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let output = self.output.lock().unwrap();
            if String::from_utf8_lossy(&output).contains(needle) {
                return;
            }
            if Instant::now() >= deadline {
                let terminal = String::from_utf8_lossy(&output).into_owned();
                drop(output);
                panic!("timed out waiting for output {needle:?}: {terminal:?}");
            }
            drop(output);
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn start_search(&mut self, binding: &str) {
        self.clear_output();
        self.send(binding);
        self.wait_for_output("Leap:");
    }

    fn cursor(&self) -> (u16, u16, usize, u16) {
        let output = self.server.run(&[
            "display-message",
            "-p",
            "-t",
            &self.pane,
            "#{copy_cursor_x} #{copy_cursor_y} #{scroll_position} #{pane_in_mode}",
        ]);
        let fields: Vec<&str> = output.trim_end().split(' ').collect();
        (
            fields[0].parse().unwrap_or(0),
            fields[1].parse().unwrap_or(0),
            fields[2].parse().unwrap_or(0),
            fields[3].parse().unwrap(),
        )
    }

    fn wait_for_cursor(&self, x: u16, y: u16) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let cursor = self.cursor();
            if (cursor.0, cursor.1) == (x, y) {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for cursor {x},{y}; current {cursor:?}; terminal: {:?}",
                    String::from_utf8_lossy(&self.output.lock().unwrap())
                );
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn assert_single_pane(&self) {
        let panes = self.server.run(&["list-panes", "-a", "-F", "#{pane_id}"]);
        assert_eq!(panes.lines().count(), 1);
    }
}

impl Drop for AttachedSession {
    fn drop(&mut self) {
        let _ = self.server.output(&["kill-server"]);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn jumps_automatically_in_both_directions_and_stays_in_copy_mode() {
    let mut session =
        AttachedSession::spawn("alpha beta\ngamma delta\nepsilon zeta\n", "epsilon zeta");
    session.server.copy_mode(&session.pane);
    let initial_cursor = session.cursor();
    session.start_search("s");
    session.send("z");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(session.cursor(), initial_cursor);
    session.send("e");
    session.wait_for_cursor(8, 2);

    thread::sleep(Duration::from_millis(300));
    session
        .server
        .run(&["send-keys", "-X", "-t", &session.pane, "top-line"]);
    assert_eq!((session.cursor().0, session.cursor().1), (0, 0));
    session.start_search("s");
    session.send("ze");
    session.wait_for_cursor(8, 2);

    assert_eq!(session.cursor().3, 1);
    assert_eq!(session.server.text_under_cursor(&session.pane), "zeta");
    session.assert_single_pane();
}

#[test]
fn autojumps_to_the_first_match_and_labels_the_remaining_targets() {
    let mut session = AttachedSession::spawn(
        "zero tq one\nsecond tq two\nthird tq three\nlast line\n",
        "third tq three",
    );
    session.server.copy_mode(&session.pane);
    session.start_search("s");
    session.send("tq");
    session.wait_for_cursor(6, 2);
    session.wait_for_output("\u{1b}[3;7H\u{1b}[?12l\u{1b}[?25h");

    session.send("s");
    session.wait_for_cursor(7, 1);
    assert_eq!(session.server.text_under_cursor(&session.pane), "tq two");
    session.assert_single_pane();
}

#[test]
fn exceeding_safe_label_capacity_disables_autojump() {
    let content = "tq tq tq\n".repeat(7);
    let mut session = AttachedSession::spawn(&content, "tq tq tq");
    session.server.copy_mode(&session.pane);
    let initial_cursor = session.cursor();
    session.start_search("s");
    session.send("tq");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(session.cursor(), initial_cursor);

    session.send("s");
    session.wait_for_cursor(0, 6);
    assert_eq!(session.server.text_under_cursor(&session.pane), "tq tq tq");
    session.assert_single_pane();
}

#[test]
fn backspace_restores_the_autojump_and_returns_to_preview() {
    let mut session = AttachedSession::spawn(
        "zero dt one\ndraw_line width\nlast dt target\n",
        "last dt target",
    );
    session.server.copy_mode(&session.pane);
    let initial_cursor = session.cursor();
    session.start_search("s");
    session.send("dt");
    session.wait_for_cursor(5, 2);

    session.clear_output();
    session.send("\u{7f}");
    session.wait_for_cursor(initial_cursor.0, initial_cursor.1);
    session.wait_for_output("\u{1b}[1mf");
    session.send("r");
    session.wait_for_cursor(0, 1);
    assert_eq!(
        session.server.text_under_cursor(&session.pane),
        "draw_line width"
    );
}

#[test]
fn first_phase_label_key_is_the_second_search_character() {
    let mut session = AttachedSession::spawn("dr zero dr one\nds target\nlast line\n", "last line");
    session.server.copy_mode(&session.pane);
    session.start_search("s");
    session.send("d");
    thread::sleep(Duration::from_millis(100));
    session.send("s");

    session.wait_for_cursor(0, 1);
    assert_eq!(session.server.text_under_cursor(&session.pane), "ds target");
    session.assert_single_pane();
}

#[test]
fn accepts_cyrillic_input() {
    let mut session = AttachedSession::spawn("первая строка\nпривет мир\nASCII\n", "первая");
    session.server.copy_mode(&session.pane);
    session.start_search("s");
    session.send("я ");
    session.wait_for_cursor(5, 0);
    assert_eq!(session.server.text_under_cursor(&session.pane), "я строка");
}

#[test]
fn preserves_pane_colors_in_popup_and_searches_plain_text() {
    let mut session = AttachedSession::spawn("\u{1b}[31mred zeta\u{1b}[0m\n", "zeta");
    session.server.copy_mode(&session.pane);
    session.start_search("s");

    let output = String::from_utf8_lossy(&session.output.lock().unwrap()).into_owned();
    assert!(output.contains("\u{1b}[31m"), "terminal output: {output:?}");

    session.send("ze");
    session.wait_for_cursor(4, 0);
    assert_eq!(session.server.text_under_cursor(&session.pane), "zeta");
}

fn place_cursor(session: &AttachedSession) {
    for arguments in [
        &["top-line"][..],
        &["-N", "1", "cursor-down"][..],
        &["-N", "2", "cursor-right"][..],
    ] {
        let mut command = vec!["send-keys", "-X", "-t", &session.pane];
        command.extend(arguments);
        session.server.run(&command);
    }
    assert_eq!(session.cursor(), (2, 1, 0, 1));
}

#[test]
fn escape_cancels_after_resize_without_cursor_changes() {
    let mut session = AttachedSession::spawn("alpha beta\ngamma delta\nepsilon zeta\n", "zeta");
    session.server.copy_mode(&session.pane);
    place_cursor(&session);
    session.start_search("s");
    session.clear_output();
    let tmux_version = session.server.run(&["-V"]);
    session
        .master
        .resize(PtySize {
            rows: 10,
            cols: 40,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    if tmux_version.starts_with("tmux 3.2") {
        thread::sleep(Duration::from_millis(300));
    } else {
        session.wait_for_output("Leap:");
        session.send("\u{1b}");
        thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(session.cursor(), (2, 1, 0, 1));
    session.assert_single_pane();
}

#[test]
fn ctrl_c_cancels_without_cursor_changes() {
    let mut session = AttachedSession::spawn("alpha beta\ngamma delta\nepsilon zeta\n", "zeta");
    session.server.copy_mode(&session.pane);
    place_cursor(&session);
    session.start_search("s");
    session.send("\u{3}");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(session.cursor(), (2, 1, 0, 1));
    session.assert_single_pane();
}

#[test]
fn escape_restores_the_original_cursor_after_autojump() {
    let mut session = AttachedSession::spawn(
        "zero dt one\ndraw_line width\nlast dt target\n",
        "last dt target",
    );
    session.server.copy_mode(&session.pane);
    let initial_cursor = session.cursor();
    session.start_search("s");
    session.send("dt");
    session.wait_for_cursor(5, 2);
    session.send("\u{1b}");

    session.wait_for_cursor(initial_cursor.0, initial_cursor.1);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(session.cursor(), initial_cursor);
    session.assert_single_pane();
}

#[test]
fn autojump_forwards_a_non_label_key_and_continues_with_yank() {
    let mut session =
        AttachedSession::spawn("zero ze one\nlast ze target\nthird line\n", "third line");
    session.server.copy_mode(&session.pane);
    session.start_search("s");
    session.send("ze");
    session.wait_for_cursor(5, 1);

    session.send("v");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(session.cursor().3, 1);
    session.send("y");

    let deadline = Instant::now() + Duration::from_secs(5);
    while session.cursor().3 != 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(session.cursor().3, 0);
    assert_eq!(session.server.run(&["show-buffer"]), "z");
    session.assert_single_pane();
}

#[test]
fn jump_then_existing_selection_and_yank_keys_work() {
    let mut session = AttachedSession::spawn("alpha beta\ngamma delta\nepsilon zeta\n", "zeta");
    session.server.copy_mode(&session.pane);
    session.start_search("s");
    session.send("ze");
    session.wait_for_cursor(8, 2);
    thread::sleep(Duration::from_millis(300));
    session.send("v");
    session.send("y");

    let deadline = Instant::now() + Duration::from_secs(5);
    while session.cursor().3 != 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(session.cursor().3, 0);
    assert_eq!(session.server.run(&["show-buffer"]), "z");
    session.assert_single_pane();
}

#[test]
fn popup_works_in_split_and_zoomed_panes_with_status_line() {
    let mut session = AttachedSession::spawn("left pane\n", "left");
    session.server.run(&["set-option", "-g", "status", "on"]);
    session
        .server
        .run(&["set-option", "-g", "status-position", "top"]);
    session
        .server
        .run(&["split-window", "-h", "-t", &session.pane, "sleep 300"]);
    let right = session.server.run(&["display-message", "-p", "#{pane_id}"]);
    session.pane = right.trim().to_owned();
    session
        .server
        .respawn(&session.pane, "right ze target\n", "ze target");
    session.server.copy_mode(&session.pane);

    let snapshot = session.server.client().snapshot(&session.pane).unwrap();
    assert!(snapshot.pane_left > 0);
    assert!(snapshot.pane_top > 0);
    session.start_search("s");
    session.send("ze");
    session.wait_for_cursor(6, 0);
    assert_eq!(session.server.text_under_cursor(&session.pane), "ze target");
    thread::sleep(Duration::from_millis(300));

    session
        .server
        .run(&["resize-pane", "-Z", "-t", &session.pane]);
    session.server.respawn(
        &session.pane,
        "zero\nright zz target\nlast line\n",
        "zz target",
    );
    session.server.copy_mode(&session.pane);
    let snapshot = session.server.client().snapshot(&session.pane).unwrap();
    assert_eq!(snapshot.pane_left, 0);
    assert!(snapshot.pane_top > 0);
    session.start_search("s");
    session.send("zz");
    session.wait_for_cursor(6, 1);
    assert_eq!(session.server.text_under_cursor(&session.pane), "zz target");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn setup_wizard_downloads_a_prebuilt_binary() {
    let releases = common::release_archive("0.1.0", env!("CARGO_BIN_EXE_tmux-leap"));
    let installation = tempfile::tempdir().unwrap();
    let binary = installation.path().join("bin/tmux-leap");
    let release_base_url = format!("file://{}", releases.path().display());
    let mut session = AttachedSession::spawn_with_options(
        "download target\n",
        "download target",
        binary.to_str().unwrap(),
        Some(&release_base_url),
    );
    session.server.copy_mode(&session.pane);
    session.clear_output();
    session.send("s");
    session.wait_for_output("tmux-leap 0.1.0 setup");

    session.send("d");
    session.wait_for_output("Leap:");

    let version = std::process::Command::new(&binary)
        .arg("--version")
        .output()
        .unwrap();
    assert!(version.status.success());
    assert_eq!(version.stdout, b"tmux-leap 0.1.0\n");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn setup_wizard_replaces_an_outdated_binary() {
    use std::os::unix::fs::PermissionsExt;

    let releases = common::release_archive("0.1.0", env!("CARGO_BIN_EXE_tmux-leap"));
    let installation = tempfile::tempdir().unwrap();
    let binary = installation.path().join("bin/tmux-leap");
    std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
    std::fs::write(&binary, "#!/bin/sh\nprintf 'tmux-leap 0.0.1\\n'\n").unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    let release_base_url = format!("file://{}", releases.path().display());
    let mut session = AttachedSession::spawn_with_options(
        "update target\n",
        "update target",
        binary.to_str().unwrap(),
        Some(&release_base_url),
    );
    session.server.copy_mode(&session.pane);
    session.clear_output();
    session.send("s");
    session.wait_for_output("Installed: tmux-leap 0.0.1");

    session.send("d");
    session.wait_for_output("Leap:");

    let version = std::process::Command::new(&binary)
        .arg("--version")
        .output()
        .unwrap();
    assert!(version.status.success());
    assert_eq!(version.stdout, b"tmux-leap 0.1.0\n");
}

#[test]
fn setup_wizard_can_be_cancelled() {
    let installation = tempfile::tempdir().unwrap();
    let binary = installation.path().join("bin/tmux-leap");
    let mut session = AttachedSession::spawn_with_options(
        "cancel target\n",
        "cancel target",
        binary.to_str().unwrap(),
        None,
    );
    session.server.copy_mode(&session.pane);
    session.clear_output();
    session.send("s");
    session.wait_for_output("tmux-leap 0.1.0 setup");

    session.clear_output();
    session.send("q");
    session.wait_for_output("cancel target");

    assert!(!binary.exists());
    assert_ne!(session.cursor().3, 0);
    session.assert_single_pane();
}
