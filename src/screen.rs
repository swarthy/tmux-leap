use std::collections::BTreeMap;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Point {
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    pub row: usize,
    pub column: usize,
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grapheme {
    pub text: String,
    pub x: u16,
    pub width: u16,
    pub ansi: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Line {
    pub text: String,
    pub graphemes: Vec<Grapheme>,
}

fn split_ansi(input: &str) -> (String, BTreeMap<usize, String>) {
    let mut text = String::with_capacity(input.len());
    let mut ansi = BTreeMap::<usize, String>::new();
    let mut characters = input.chars().peekable();

    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            text.push(character);
            continue;
        }
        if characters.next_if(|character| *character == '[').is_none() {
            continue;
        }

        let mut sequence = "\u{1b}[".to_owned();
        let mut is_sgr = false;
        for character in characters.by_ref() {
            sequence.push(character);
            if ('@'..='~').contains(&character) {
                is_sgr = character == 'm';
                break;
            }
        }
        if is_sgr {
            ansi.entry(text.len()).or_default().push_str(&sequence);
        }
    }

    (text, ansi)
}

impl Line {
    pub fn new(input: &str) -> Self {
        let (text, mut ansi) = split_ansi(input);
        let mut x = 0_u16;
        let graphemes = text
            .grapheme_indices(true)
            .map(|(index, grapheme)| {
                let width = if grapheme == "\t" {
                    8 - (x % 8)
                } else {
                    UnicodeWidthStr::width(grapheme) as u16
                };
                let result = Grapheme {
                    text: grapheme.to_owned(),
                    x,
                    width,
                    ansi: ansi.remove(&index).unwrap_or_default(),
                };
                x = x.saturating_add(width);
                result
            })
            .collect();

        Self { text, graphemes }
    }

    pub fn display_width(&self) -> u16 {
        self.graphemes
            .last()
            .map_or(0, |grapheme| grapheme.x.saturating_add(grapheme.width))
    }

    pub fn rendered(&self) -> String {
        self.graphemes
            .iter()
            .map(|grapheme| {
                if grapheme.text == "\t" {
                    " ".repeat(grapheme.width as usize)
                } else {
                    grapheme.text.clone()
                }
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.graphemes.is_empty()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Screen {
    pub width: u16,
    pub height: u16,
    pub lines: Vec<Line>,
}

impl Screen {
    pub fn from_capture(capture: &str, width: u16, height: u16) -> Self {
        let capture = capture.strip_suffix('\n').unwrap_or(capture);
        let mut lines: Vec<&str> = capture.split('\n').collect();
        lines.resize(height as usize, "");
        lines.truncate(height as usize);
        Self::from_lines(lines, width, height)
    }

    pub fn from_lines<S: AsRef<str>>(
        lines: impl IntoIterator<Item = S>,
        width: u16,
        height: u16,
    ) -> Self {
        let mut lines: Vec<Line> = lines
            .into_iter()
            .map(|line| Line::new(line.as_ref()))
            .collect();
        lines.resize_with(height as usize, || Line::new(""));
        lines.truncate(height as usize);
        Self {
            width,
            height,
            lines,
        }
    }

    pub fn first_line_is_empty(&self) -> bool {
        self.lines.first().is_none_or(Line::is_empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_terminal_cells_for_unicode() {
        let line = Line::new("a中e\u{301}👩\u{200d}💻z");

        let positions: Vec<(u16, u16)> = line
            .graphemes
            .iter()
            .map(|grapheme| (grapheme.x, grapheme.width))
            .collect();
        assert_eq!(positions, [(0, 1), (1, 2), (3, 1), (4, 2), (6, 1)]);
        assert_eq!(line.display_width(), 7);
    }

    #[test]
    fn expands_tabs_at_tab_stops() {
        let line = Line::new("a\tb");
        assert_eq!(line.rendered(), format!("a{}b", " ".repeat(7)));
        assert_eq!(line.graphemes[2].x, 8);
    }

    #[test]
    fn preserves_sgr_styles_separately_from_text() {
        let line = Line::new("\u{1b}[31mred\u{1b}[39m plain \u{1b}[1;38;2;1;2;3mrgb\u{1b}[0m");

        assert_eq!(line.text, "red plain rgb");
        assert_eq!(line.rendered(), "red plain rgb");
        assert_eq!(line.graphemes[0].ansi, "\u{1b}[31m");
        assert_eq!(line.graphemes[1].ansi, "");
        assert_eq!(line.graphemes[3].ansi, "\u{1b}[39m");
        assert_eq!(line.graphemes[10].ansi, "\u{1b}[1;38;2;1;2;3m");
        assert_eq!(line.graphemes[10].x, 10);
        assert_eq!(line.display_width(), 13);
    }

    #[test]
    fn capture_preserves_visible_empty_rows() {
        let screen = Screen::from_capture("first\n\nthird\n", 20, 5);
        assert_eq!(screen.lines.len(), 5);
        assert_eq!(screen.lines[0].text, "first");
        assert!(screen.lines[1].is_empty());
        assert_eq!(screen.lines[2].text, "third");
        assert!(screen.lines[4].is_empty());
    }
}
