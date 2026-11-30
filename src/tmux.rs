use std::process::Command;

use crossterm::event::{KeyCode, KeyEvent};

use crate::{
    Error, Result,
    cursor::{legacy_cursor_steps, movement_commands},
    screen::{Point, Position, Screen},
};

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub pane_id: String,
    pub screen: Screen,
    pub cursor: Point,
    pub scroll_position: usize,
    pub pane_left: u16,
    pub pane_top: u16,
}

#[derive(Clone, Debug)]
pub struct TmuxOptions {
    pub labels: String,
    pub safe_labels: String,
    pub case_mode: String,
    pub label_style: String,
    pub match_style: String,
    pub status_style: String,
}

#[derive(Clone, Debug)]
pub struct Tmux {
    program: String,
    socket: Option<String>,
}

impl Default for Tmux {
    fn default() -> Self {
        Self {
            program: std::env::var("TMUX_LEAP_TMUX_BIN").unwrap_or_else(|_| "tmux".to_owned()),
            socket: None,
        }
    }
}

impl Tmux {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            socket: None,
        }
    }

    pub fn with_socket(program: impl Into<String>, socket: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            socket: Some(socket.into()),
        }
    }

    pub fn run(&self, arguments: &[&str]) -> Result<String> {
        let mut command = Command::new(&self.program);
        if let Some(socket) = &self.socket {
            command.arg("-L").arg(socket);
        }
        let output = command
            .args(arguments)
            .output()
            .map_err(|error| Error::new(format!("failed to run tmux: {error}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(Error::new(format!(
                "tmux {} failed: {}{}",
                arguments.join(" "),
                stderr.trim(),
                if stderr.is_empty() { stdout.trim() } else { "" }
            )));
        }
        String::from_utf8(output.stdout).map_err(|_| Error::new("tmux returned non-UTF-8 output"))
    }

    pub fn snapshot(&self, pane_id: &str) -> Result<Snapshot> {
        let metadata = self.run(&[
            "display-message",
            "-p",
            "-t",
            pane_id,
            "#{pane_width} #{pane_height} #{copy_cursor_x} #{copy_cursor_y} #{scroll_position} #{pane_in_mode} #{pane_left} #{pane_top} #{status-position} #{status}",
        ])?;
        let fields: Vec<&str> = metadata.trim_end().split(' ').collect();
        if fields.len() != 10 {
            return Err(Error::new(format!(
                "unexpected tmux pane metadata: {metadata:?}"
            )));
        }
        let parse = |index: usize, name: &str| -> Result<u16> {
            fields[index]
                .parse()
                .map_err(|_| Error::new(format!("invalid tmux {name} value: {:?}", fields[index])))
        };
        let width = parse(0, "pane_width")?;
        let height = parse(1, "pane_height")?;
        let cursor = Point {
            x: parse(2, "copy_cursor_x")?,
            y: parse(3, "copy_cursor_y")?,
        };
        let scroll_position = if fields[4].is_empty() {
            0
        } else {
            fields[4]
                .parse()
                .map_err(|_| Error::new("invalid tmux scroll_position"))?
        };
        if fields[5] == "0" {
            return Err(Error::new("tmux-leap must be started from copy mode"));
        }
        let pane_left = parse(6, "pane_left")?;
        let status_lines = match fields[9] {
            "off" => 0,
            "on" => 1,
            value => value
                .parse::<u16>()
                .map_err(|_| Error::new("invalid tmux status line count"))?,
        };
        let status_offset = if fields[8] == "top" { status_lines } else { 0 };
        let pane_top = parse(7, "pane_top")? + status_offset;
        let start = -(scroll_position as isize);
        let end = start + height as isize - 1;
        let start = start.to_string();
        let end = end.to_string();
        let capture = self.run(&[
            "capture-pane",
            "-p",
            "-e",
            "-t",
            pane_id,
            "-S",
            &start,
            "-E",
            &end,
        ])?;

        Ok(Snapshot {
            pane_id: pane_id.to_owned(),
            screen: Screen::from_capture(&capture, width, height),
            cursor,
            scroll_position,
            pane_left,
            pane_top,
        })
    }

    pub fn options(&self) -> Result<TmuxOptions> {
        let output = self.run(&["show-options", "-g"])?;
        let option = |name: &str, default: &str| {
            output
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(char::is_whitespace)?;
                    (key == name).then(|| parse_option_value(value))
                })
                .unwrap_or_else(|| default.to_owned())
        };
        Ok(TmuxOptions {
            labels: option("@tmux-leap-labels", crate::labels::DEFAULT_LABELS),
            safe_labels: option("@tmux-leap-safe-labels", crate::labels::DEFAULT_SAFE_LABELS),
            case_mode: option("@tmux-leap-case", "smart"),
            label_style: option("@tmux-leap-label-style", "fg=black,bg=yellow,bold"),
            match_style: option("@tmux-leap-match-style", "fg=black,bg=cyan"),
            status_style: option("@tmux-leap-status-style", "fg=yellow"),
        })
    }

    pub fn send_key(&self, pane_id: &str, key: KeyEvent) -> Result<()> {
        let (literal, key) = match key.code {
            KeyCode::Char(character) => (true, character.to_string()),
            KeyCode::Up => (false, "Up".to_owned()),
            KeyCode::Down => (false, "Down".to_owned()),
            KeyCode::Left => (false, "Left".to_owned()),
            KeyCode::Right => (false, "Right".to_owned()),
            KeyCode::Home => (false, "Home".to_owned()),
            KeyCode::End => (false, "End".to_owned()),
            KeyCode::PageUp => (false, "PageUp".to_owned()),
            KeyCode::PageDown => (false, "PageDown".to_owned()),
            _ => return Err(Error::new("unsupported forwarded key")),
        };
        let mut arguments = vec!["send-keys"];
        if literal {
            arguments.push("-l");
        }
        arguments.extend(["-t", pane_id, "--", &key]);
        self.run(&arguments)?;
        Ok(())
    }

    pub fn move_to(&self, snapshot: &Snapshot, position: Position) -> Result<()> {
        let legacy_cells = self.run(&["-V"])?.starts_with("tmux 3.2");
        let column = if legacy_cells {
            legacy_cursor_steps(&snapshot.screen.lines[position.row], position.column)
        } else {
            position.column
        };
        let position = Position { column, ..position };
        for command in movement_commands(position, snapshot.screen.first_line_is_empty()) {
            let arguments: Vec<&str> = command.iter().map(String::as_str).collect();
            let mut tmux_arguments = vec!["send-keys", "-X", "-t", &snapshot.pane_id];
            tmux_arguments.extend(arguments);
            self.run(&tmux_arguments)?;
        }
        Ok(())
    }
}

fn parse_option_value(value: &str) -> String {
    let value = value.trim();
    let value = if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    };
    let mut result = String::new();
    let mut escaped = false;
    for character in value.chars() {
        if escaped {
            result.push(character);
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else {
            result.push(character);
        }
    }
    if escaped {
        result.push('\\');
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tmux_option_quoting() {
        assert_eq!(parse_option_value("\"asdf\""), "asdf");
        assert_eq!(parse_option_value("'a b'"), "a b");
        assert_eq!(parse_option_value("a\\ b"), "a b");
        assert_eq!(parse_option_value("a\\"), "a\\");
    }
}
