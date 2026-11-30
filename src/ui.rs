use std::io::{self, Write};

use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{
        DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers, read,
    },
    execute, queue,
    style::{
        Attribute, Color, Print, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor,
    },
    terminal::{self, Clear, ClearType, disable_raw_mode, enable_raw_mode},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{
    Error, Result,
    labels::generate_labels,
    screen::{Line, Point, Position, Screen},
    search::{CaseMode, Match, Query, find_matches, sort_by_cursor},
    tmux::TmuxOptions,
};

#[derive(Clone, Debug)]
pub struct UiOptions {
    pub labels: String,
    pub case_mode: CaseMode,
    pub label_style: Style,
    pub match_style: Style,
    pub status_style: Style,
}

impl TryFrom<TmuxOptions> for UiOptions {
    type Error = Error;

    fn try_from(options: TmuxOptions) -> Result<Self> {
        let case_mode = match options.case_mode.to_ascii_lowercase().as_str() {
            "smart" | "upper" => CaseMode::Smart,
            "sensitive" | "casesensitive" | "on" => CaseMode::Sensitive,
            "insensitive" | "ignorecase" | "off" => CaseMode::Insensitive,
            value => {
                return Err(Error::new(format!(
                    "invalid @tmux-leap-case value {value:?}; expected smart, sensitive or insensitive"
                )));
            }
        };
        Ok(Self {
            labels: options.labels,
            case_mode,
            label_style: Style::parse(&options.label_style)?,
            match_style: Style::parse(&options.match_style)?,
            status_style: Style::parse(&options.status_style)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    foreground: Option<Color>,
    background: Option<Color>,
    bold: bool,
}

impl Style {
    fn parse(value: &str) -> Result<Self> {
        let mut style = Self::default();
        for part in value
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            match part.to_ascii_lowercase().as_str() {
                "bold" => style.bold = true,
                "nobold" | "none" | "default" => {}
                value if value.starts_with("fg=") => {
                    style.foreground = Some(parse_color(&value[3..])?);
                }
                value if value.starts_with("bg=") => {
                    style.background = Some(parse_color(&value[3..])?);
                }
                value => {
                    return Err(Error::new(format!(
                        "unsupported tmux style component {value:?}"
                    )));
                }
            }
        }
        Ok(style)
    }

    fn apply(self, writer: &mut impl Write) -> Result<()> {
        queue!(writer, ResetColor, SetAttribute(Attribute::Reset))?;
        if let Some(color) = self.foreground {
            queue!(writer, SetForegroundColor(color))?;
        }
        if let Some(color) = self.background {
            queue!(writer, SetBackgroundColor(color))?;
        }
        if self.bold {
            queue!(writer, SetAttribute(Attribute::Bold))?;
        }
        Ok(())
    }
}

fn parse_color(value: &str) -> Result<Color> {
    let lower = value.to_ascii_lowercase();
    let color = match lower.as_str() {
        "default" => Color::Reset,
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "cyan" => Color::Cyan,
        "white" => Color::White,
        "brightblack" | "bright-black" => Color::DarkGrey,
        "brightred" | "bright-red" => Color::DarkRed,
        "brightgreen" | "bright-green" => Color::DarkGreen,
        "brightyellow" | "bright-yellow" => Color::DarkYellow,
        "brightblue" | "bright-blue" => Color::DarkBlue,
        "brightmagenta" | "bright-magenta" => Color::DarkMagenta,
        "brightcyan" | "bright-cyan" => Color::DarkCyan,
        "brightwhite" | "bright-white" => Color::Grey,
        value if value.starts_with('#') && value.len() == 7 => {
            let red = u8::from_str_radix(&value[1..3], 16)
                .map_err(|_| Error::new("invalid RGB foreground color"))?;
            let green = u8::from_str_radix(&value[3..5], 16)
                .map_err(|_| Error::new("invalid RGB foreground color"))?;
            let blue = u8::from_str_radix(&value[5..7], 16)
                .map_err(|_| Error::new("invalid RGB foreground color"))?;
            Color::Rgb {
                r: red,
                g: green,
                b: blue,
            }
        }
        value => {
            let number = value
                .strip_prefix("colour")
                .or_else(|| value.strip_prefix("color"))
                .unwrap_or(value)
                .parse::<u8>()
                .map_err(|_| Error::new(format!("unsupported tmux color {value:?}")))?;
            Color::AnsiValue(number)
        }
    };
    Ok(color)
}

pub struct TerminalGuard;

impl TerminalGuard {
    pub fn new() -> Result<Self> {
        enable_raw_mode()?;
        if let Err(error) = execute!(io::stdout(), Hide, EnableBracketedPaste) {
            let _ = disable_raw_mode();
            return Err(error.into());
        }
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            ResetColor,
            SetAttribute(Attribute::Reset),
            Show,
            DisableBracketedPaste
        );
        let _ = disable_raw_mode();
    }
}

#[derive(Clone, Debug)]
struct LabeledMatch {
    matched: Match,
    label: String,
}

pub fn run(screen: &Screen, cursor: Point, options: &UiOptions) -> Result<Option<Position>> {
    const SEARCH_LENGTH: usize = 2;
    let mut viewport = terminal::size()?;
    let mut query = String::new();

    'search: loop {
        while query.graphemes(true).count() < SEARCH_LENGTH {
            draw(screen, viewport, &query, &[], "", None, options)?;
            match read()? {
                Event::Key(event) if is_cancel(&event) => return Ok(None),
                Event::Key(event) if is_press(&event) => match event.code {
                    KeyCode::Backspace => {
                        query.pop();
                    }
                    KeyCode::Char(character)
                        if !event.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        query.push(character);
                    }
                    _ => {}
                },
                Event::Paste(text) => query.push_str(&text),
                Event::Resize(width, height) => viewport = (width, height),
                _ => {}
            }
            truncate_to_graphemes(&mut query, SEARCH_LENGTH);
        }

        let parsed_query = Query::new(&query)?;
        let mut matches = find_matches(screen, &parsed_query, options.case_mode);
        if matches.is_empty() {
            draw(
                screen,
                viewport,
                &query,
                &[],
                "",
                Some("No matches"),
                options,
            )?;
            return Ok(None);
        }
        if matches.len() == 1 {
            return Ok(Some(matches[0].position));
        }
        sort_by_cursor(&mut matches, cursor, screen.width);
        let labels = generate_labels(matches.len(), &options.labels)?;
        let labeled: Vec<LabeledMatch> = matches
            .into_iter()
            .zip(labels)
            .map(|(matched, label)| LabeledMatch { matched, label })
            .collect();
        let mut typed = String::new();

        loop {
            let visible: Vec<LabeledMatch> = labeled
                .iter()
                .filter(|candidate| candidate.label.starts_with(&typed))
                .cloned()
                .collect();
            let message = visible.is_empty().then_some("No such label");
            draw(screen, viewport, &query, &visible, &typed, message, options)?;
            match read()? {
                Event::Key(event) if is_cancel(&event) => return Ok(None),
                Event::Key(event) if is_press(&event) => match event.code {
                    KeyCode::Backspace if typed.is_empty() => {
                        query = query.graphemes(true).take(SEARCH_LENGTH - 1).collect();
                        continue 'search;
                    }
                    KeyCode::Backspace => {
                        typed.pop();
                    }
                    KeyCode::Char(character)
                        if !event.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        typed.push(character);
                        if let Some(selected) =
                            visible.iter().find(|candidate| candidate.label == typed)
                        {
                            return Ok(Some(selected.matched.position));
                        }
                    }
                    _ => {}
                },
                Event::Paste(text) => {
                    for character in text.chars() {
                        typed.push(character);
                        let visible: Vec<&LabeledMatch> = labeled
                            .iter()
                            .filter(|candidate| candidate.label.starts_with(&typed))
                            .collect();
                        if let Some(selected) =
                            visible.iter().find(|candidate| candidate.label == typed)
                        {
                            return Ok(Some(selected.matched.position));
                        }
                    }
                }
                Event::Resize(width, height) => viewport = (width, height),
                _ => {}
            }
        }
    }
}

fn is_press(event: &KeyEvent) -> bool {
    event.kind != KeyEventKind::Release
}

fn is_cancel(event: &KeyEvent) -> bool {
    is_press(event)
        && (event.code == KeyCode::Esc
            || (event.code == KeyCode::Char('c')
                && event.modifiers.contains(KeyModifiers::CONTROL)))
}

fn truncate_to_graphemes(input: &mut String, count: usize) {
    if input.graphemes(true).count() <= count {
        return;
    }
    *input = input.graphemes(true).take(count).collect();
}

fn draw(
    screen: &Screen,
    viewport: (u16, u16),
    query: impl AsRef<str>,
    labels: &[LabeledMatch],
    typed: &str,
    message: Option<&str>,
    options: &UiOptions,
) -> Result<()> {
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    queue!(
        writer,
        ResetColor,
        SetAttribute(Attribute::Reset),
        Clear(ClearType::All)
    )?;
    let (viewport_width, viewport_height) = viewport;
    for (row, line) in screen
        .lines
        .iter()
        .enumerate()
        .take(viewport_height as usize)
    {
        draw_line(&mut writer, line, row as u16, viewport_width)?;
    }
    for candidate in labels {
        let matched = &candidate.matched;
        if matched.position.y >= viewport_height {
            continue;
        }
        let line = &screen.lines[matched.position.row];
        options.match_style.apply(&mut writer)?;
        for grapheme in line
            .graphemes
            .iter()
            .skip(matched.position.column)
            .take(query.as_ref().graphemes(true).count())
        {
            if grapheme.x < viewport_width {
                queue!(
                    writer,
                    MoveTo(grapheme.x, matched.position.y),
                    Print(&grapheme.text)
                )?;
            }
        }
    }
    for candidate in labels {
        let remaining = candidate
            .label
            .strip_prefix(typed)
            .unwrap_or(&candidate.label);
        if remaining.is_empty() || candidate.matched.position.y >= viewport_height {
            continue;
        }
        let label_width = UnicodeWidthStr::width(remaining) as u16;
        if label_width > viewport_width {
            continue;
        }
        let x = candidate
            .matched
            .position
            .x
            .min(viewport_width - label_width);
        options.label_style.apply(&mut writer)?;
        queue!(
            writer,
            MoveTo(x, candidate.matched.position.y),
            Print(remaining)
        )?;
    }
    if let Some(message) = message {
        draw_status(&mut writer, message, viewport, options.status_style)?;
    } else if labels.is_empty() {
        let prompt = format!("Leap: {}", query.as_ref());
        draw_status(&mut writer, &prompt, viewport, options.status_style)?;
    }
    queue!(writer, ResetColor, SetAttribute(Attribute::Reset))?;
    writer.flush()?;
    Ok(())
}

fn draw_line(writer: &mut impl Write, line: &Line, row: u16, width: u16) -> Result<()> {
    queue!(writer, MoveTo(0, row))?;
    let mut x = 0_u16;
    for grapheme in &line.graphemes {
        if grapheme.x >= width {
            break;
        }
        let text = if grapheme.text == "\t" {
            " ".repeat(grapheme.width as usize)
        } else {
            grapheme.text.clone()
        };
        queue!(writer, MoveTo(grapheme.x, row), Print(text))?;
        x = grapheme.x.saturating_add(grapheme.width);
    }
    if x < width {
        queue!(
            writer,
            MoveTo(x, row),
            Print(" ".repeat((width - x) as usize))
        )?;
    }
    Ok(())
}

fn draw_status(
    writer: &mut impl Write,
    text: &str,
    viewport: (u16, u16),
    style: Style,
) -> Result<()> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return Ok(());
    }
    let text_width = UnicodeWidthStr::width(text) as u16;
    if text_width > width {
        return Ok(());
    }
    style.apply(writer)?;
    queue!(writer, MoveTo(width - text_width, height - 1), Print(text))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_pasted_input_by_grapheme() {
        let mut input = "e\u{301}xy".to_owned();
        truncate_to_graphemes(&mut input, 1);
        assert_eq!(input, "e\u{301}");
    }

    #[test]
    fn parses_tmux_styles() {
        let style = Style::parse("fg=colour250,bg=#010203,bold").unwrap();
        assert_eq!(style.foreground, Some(Color::AnsiValue(250)));
        assert_eq!(style.background, Some(Color::Rgb { r: 1, g: 2, b: 3 }));
        assert!(style.bold);
        assert!(Style::parse("blink").is_err());
    }
}
