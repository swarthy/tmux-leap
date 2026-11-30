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
        command.env("TMUX_LEAP_BIN", env!("CARGO_BIN_EXE_tmux-leap"));
        command.env("TMUX_LEAP_TMUX_BIN", tmux_binary());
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
fn two_character_search_filters_labels() {
    let mut session = AttachedSession::spawn(
        "zero tq one\nsecond tq two\nthird tq three\nlast line\n",
        "third tq three",
    );
    session.server.copy_mode(&session.pane);
    session.start_search("s");
    session.send("tq");
    thread::sleep(Duration::from_millis(200));
    session.send("a");
    session.wait_for_cursor(6, 2);

    assert_eq!(session.server.text_under_cursor(&session.pane), "tq three");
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
