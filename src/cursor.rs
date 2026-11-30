use unicode_width::UnicodeWidthChar;

use crate::screen::{Line, Position};

pub fn legacy_cursor_steps(line: &Line, column: usize) -> usize {
    line.graphemes
        .iter()
        .take(column)
        .flat_map(|grapheme| grapheme.text.chars())
        .filter(|character| UnicodeWidthChar::width(*character).unwrap_or(0) > 0)
        .count()
}

pub fn movement_commands(position: Position, blank_first_row: bool) -> Vec<Vec<String>> {
    let mut commands = vec![vec!["top-line".to_owned()]];
    if position.row > 0 {
        if blank_first_row {
            commands.push(vec!["begin-selection".to_owned()]);
            commands.push(vec!["rectangle-toggle".to_owned()]);
        }
        commands.push(vec![
            "-N".to_owned(),
            position.row.to_string(),
            "cursor-down".to_owned(),
        ]);
        if blank_first_row {
            commands.push(vec!["rectangle-toggle".to_owned()]);
            commands.push(vec!["clear-selection".to_owned()]);
        }
    }
    if position.column > 0 {
        commands.push(vec![
            "-N".to_owned(),
            position.column.to_string(),
            "cursor-right".to_owned(),
        ]);
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_commands_without_shell_interpolation() {
        let commands = movement_commands(
            Position {
                row: 2,
                column: 3,
                x: 5,
                y: 2,
            },
            false,
        );
        assert_eq!(
            commands,
            vec![
                vec!["top-line".to_owned()],
                vec!["-N".to_owned(), "2".to_owned(), "cursor-down".to_owned()],
                vec!["-N".to_owned(), "3".to_owned(), "cursor-right".to_owned()],
            ]
        );
    }

    #[test]
    fn works_around_cursor_down_after_an_empty_first_row() {
        let commands = movement_commands(
            Position {
                row: 1,
                column: 0,
                x: 0,
                y: 1,
            },
            true,
        );
        assert!(commands.contains(&vec!["rectangle-toggle".to_owned()]));
        assert!(commands.contains(&vec!["clear-selection".to_owned()]));
    }

    #[test]
    fn counts_legacy_tmux_cursor_cells() {
        let line = Line::new("a👨\u{200d}💻e\u{301}b");
        assert_eq!(legacy_cursor_steps(&line, 3), 4);
    }
}
