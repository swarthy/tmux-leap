use std::io::{self, Write};

use crossterm::{
    SynchronizedUpdate,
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
    labels::{generate_labels, should_autojump},
    screen::{Line, Point, Position, Screen},
    search::{
        CaseMode, Match, PairMatch, Query, find_matches, find_pair_matches, group_pair_matches,
        sort_by_cursor, sort_pairs_by_cursor,
    },
    tmux::TmuxOptions,
};

#[derive(Clone, Debug)]
pub struct UiOptions {
    pub labels: String,
    pub safe_labels: String,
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
            safe_labels: options.safe_labels,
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

#[derive(Default)]
struct Frame<'a> {
    query: &'a str,
    labels: &'a [LabeledMatch],
    typed: &'a str,
    message: Option<&'a str>,
    cursor: Option<Point>,
    clear: bool,
}

struct LabelStrategy<'a> {
    autojump: bool,
    alphabet: &'a str,
    skip: usize,
}

fn label_strategy<'a>(
    target_count: usize,
    labels: &'a str,
    safe_labels: &'a str,
) -> LabelStrategy<'a> {
    let autojump = should_autojump(target_count, labels, safe_labels);
    let alphabet = if autojump && !safe_labels.is_empty() {
        safe_labels
    } else {
        labels
    };
    LabelStrategy {
        autojump,
        alphabet,
        skip: usize::from(autojump),
    }
}

fn preview_labels(
    matches: Vec<PairMatch>,
    alphabet: &str,
    safe_alphabet: &str,
) -> Result<Vec<LabeledMatch>> {
    let mut labels = Vec::new();
    for (_, group) in group_pair_matches(matches) {
        let strategy = label_strategy(group.len(), alphabet, safe_alphabet);
        let group_labels =
            generate_labels(group.len().saturating_sub(strategy.skip), strategy.alphabet)?;
        labels.extend(
            group
                .into_iter()
                .skip(strategy.skip)
                .zip(group_labels)
                .filter(|(matched, _)| matched.previewable)
                .map(|(matched, label)| LabeledMatch {
                    matched: matched.matched,
                    label,
                }),
        );
    }
    Ok(labels)
}

fn selection_labels(
    matches: &[Match],
    alphabet: &str,
    safe_alphabet: &str,
) -> Result<(Vec<LabeledMatch>, bool)> {
    let strategy = label_strategy(matches.len(), alphabet, safe_alphabet);
    let labels = generate_labels(
        matches.len().saturating_sub(strategy.skip),
        strategy.alphabet,
    )?;
    let labeled = matches
        .iter()
        .skip(strategy.skip)
        .cloned()
        .zip(labels)
        .map(|(matched, label)| LabeledMatch { matched, label })
        .collect();
    Ok((labeled, strategy.autojump))
}

fn cursor_position(screen: &Screen, cursor: Point) -> Position {
    let row = (cursor.y as usize).min(screen.lines.len().saturating_sub(1));
    let column = screen.lines[row]
        .graphemes
        .iter()
        .position(|grapheme| grapheme.x >= cursor.x)
        .unwrap_or(screen.lines[row].graphemes.len());
    Position {
        row,
        column,
        x: cursor.x,
        y: cursor.y,
    }
}

#[derive(Clone, Debug)]
pub struct Selection {
    pub position: Position,
    pub next_key: Option<KeyEvent>,
}

impl Selection {
    fn new(position: Position) -> Self {
        Self {
            position,
            next_key: None,
        }
    }

    fn with_next_key(position: Position, key: KeyEvent) -> Self {
        Self {
            position,
            next_key: Some(key),
        }
    }
}

pub fn run(
    screen: &Screen,
    cursor: Point,
    options: &UiOptions,
    mut on_autojump: impl FnMut(Position) -> Result<()>,
) -> Result<Option<Selection>> {
    const SEARCH_LENGTH: usize = 2;
    let original_position = cursor_position(screen, cursor);
    let mut viewport = terminal::size()?;
    let mut query = String::new();
    let mut clear = true;

    'search: loop {
        while query.graphemes(true).count() < SEARCH_LENGTH {
            let labels = if query.is_empty() {
                Vec::new()
            } else {
                let parsed_query = Query::new(&query)?;
                let mut matches = find_pair_matches(screen, &parsed_query, options.case_mode);
                if matches.is_empty() {
                    draw(
                        screen,
                        viewport,
                        Frame {
                            query: &query,
                            message: Some("No matches"),
                            clear,
                            ..Default::default()
                        },
                        options,
                    )?;
                    return Ok(None);
                }
                sort_pairs_by_cursor(&mut matches, cursor, screen.width);
                preview_labels(matches, &options.labels, &options.safe_labels)?
            };
            draw(
                screen,
                viewport,
                Frame {
                    query: &query,
                    labels: &labels,
                    clear,
                    ..Default::default()
                },
                options,
            )?;
            clear = false;
            match read()? {
                Event::Key(event) if is_cancel(&event) => return Ok(None),
                Event::Key(event) if is_press(&event) => match event.code {
                    KeyCode::Backspace => {
                        query.clear();
                    }
                    KeyCode::Char(character)
                        if !event.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        query.push(character);
                    }
                    _ => {}
                },
                Event::Paste(text) => query.push_str(&text),
                Event::Resize(width, height) => {
                    viewport = (width, height);
                    clear = true;
                }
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
                Frame {
                    query: &query,
                    message: Some("No matches"),
                    clear,
                    ..Default::default()
                },
                options,
            )?;
            return Ok(None);
        }
        sort_by_cursor(&mut matches, cursor, screen.width);
        let (labeled, autojump) =
            selection_labels(&matches, &options.labels, &options.safe_labels)?;
        if autojump && matches.len() == 1 {
            return Ok(Some(Selection::new(matches[0].position)));
        }
        if autojump {
            on_autojump(matches[0].position)?;
        }
        let mut typed = String::new();

        loop {
            let visible: Vec<LabeledMatch> = labeled
                .iter()
                .filter(|candidate| candidate.label.starts_with(&typed))
                .cloned()
                .collect();
            let message = visible.is_empty().then_some("No such label");
            draw(
                screen,
                viewport,
                Frame {
                    query: &query,
                    labels: &visible,
                    typed: &typed,
                    message,
                    cursor: autojump.then_some(Point {
                        x: matches[0].position.x,
                        y: matches[0].position.y,
                    }),
                    clear,
                },
                options,
            )?;
            clear = false;
            match read()? {
                Event::Key(event) if is_cancel(&event) => {
                    if autojump {
                        on_autojump(original_position)?;
                    }
                    return Ok(None);
                }
                Event::Key(event) if is_press(&event) => match event.code {
                    KeyCode::Backspace if typed.is_empty() => {
                        if autojump {
                            on_autojump(original_position)?;
                        }
                        query = query.graphemes(true).take(SEARCH_LENGTH - 1).collect();
                        continue 'search;
                    }
                    KeyCode::Backspace => {
                        typed.pop();
                    }
                    KeyCode::Enter => {
                        return Ok(Some(Selection::new(matches[0].position)));
                    }
                    KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::Left
                    | KeyCode::Right
                    | KeyCode::Home
                    | KeyCode::End
                    | KeyCode::PageUp
                    | KeyCode::PageDown
                        if autojump && typed.is_empty() =>
                    {
                        return Ok(Some(Selection::with_next_key(matches[0].position, event)));
                    }
                    KeyCode::Char(character)
                        if !event.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        let was_empty = typed.is_empty();
                        typed.push(character);
                        if let Some(selected) =
                            visible.iter().find(|candidate| candidate.label == typed)
                        {
                            return Ok(Some(Selection::new(selected.matched.position)));
                        }
                        if autojump
                            && was_empty
                            && !event.modifiers.contains(KeyModifiers::ALT)
                            && !visible
                                .iter()
                                .any(|candidate| candidate.label.starts_with(&typed))
                        {
                            return Ok(Some(Selection::with_next_key(matches[0].position, event)));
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
                            return Ok(Some(Selection::new(selected.matched.position)));
                        }
                    }
                }
                Event::Resize(width, height) => {
                    viewport = (width, height);
                    clear = true;
                }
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
    frame: Frame<'_>,
    options: &UiOptions,
) -> Result<()> {
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    draw_to(&mut writer, screen, viewport, frame, options)
}

fn draw_to(
    writer: &mut impl Write,
    screen: &Screen,
    viewport: (u16, u16),
    frame: Frame<'_>,
    options: &UiOptions,
) -> Result<()> {
    let Frame {
        query,
        labels,
        typed,
        message,
        cursor,
        clear,
    } = frame;
    writer.sync_update(|writer| -> Result<()> {
        queue!(writer, ResetColor, SetAttribute(Attribute::Reset))?;
        if clear {
            queue!(writer, Clear(ClearType::All))?;
        }
        let (viewport_width, viewport_height) = viewport;
        for (row, line) in screen
            .lines
            .iter()
            .enumerate()
            .take(viewport_height as usize)
        {
            draw_line(writer, line, row as u16, viewport_width)?;
        }
        for candidate in labels {
            let matched = &candidate.matched;
            if matched.position.y >= viewport_height {
                continue;
            }
            let line = &screen.lines[matched.position.row];
            options.match_style.apply(writer)?;
            for grapheme in line
                .graphemes
                .iter()
                .skip(matched.position.column)
                .take(query.graphemes(true).count())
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
            options.label_style.apply(writer)?;
            queue!(
                writer,
                MoveTo(x, candidate.matched.position.y),
                Print(remaining)
            )?;
        }
        if let Some(message) = message {
            draw_status(writer, message, viewport, options.status_style)?;
        } else if labels.is_empty() {
            let prompt = format!("Leap: {query}");
            draw_status(writer, &prompt, viewport, options.status_style)?;
        }
        queue!(writer, ResetColor, SetAttribute(Attribute::Reset))?;
        if let Some(cursor) =
            cursor.filter(|cursor| cursor.x < viewport_width && cursor.y < viewport_height)
        {
            queue!(writer, MoveTo(cursor.x, cursor.y), Show)?;
        } else {
            queue!(writer, Hide)?;
        }
        Ok(())
    })?
}

fn draw_line(writer: &mut impl Write, line: &Line, row: u16, width: u16) -> Result<()> {
    queue!(
        writer,
        MoveTo(0, row),
        ResetColor,
        SetAttribute(Attribute::Reset)
    )?;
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
        queue!(
            writer,
            MoveTo(grapheme.x, row),
            Print(&grapheme.ansi),
            Print(text)
        )?;
        x = grapheme.x.saturating_add(grapheme.width);
    }
    if x < width {
        queue!(
            writer,
            ResetColor,
            SetAttribute(Attribute::Reset),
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

    fn preview(text: &str, query: &str) -> Vec<LabeledMatch> {
        let screen = Screen::from_capture(text, 80, 1);
        let mut matches = find_pair_matches(&screen, &Query::new(query).unwrap(), CaseMode::Smart);
        sort_pairs_by_cursor(&mut matches, Point::default(), screen.width);
        preview_labels(matches, "abc", "abc").unwrap()
    }

    #[test]
    fn preview_leaves_single_group_targets_unlabeled() {
        assert!(preview("grapheme", "g").is_empty());
        assert!(preview("draw_line width", "d").is_empty());
    }

    #[test]
    fn preview_assigns_labels_independently_within_second_character_groups() {
        let labels = preview("da da db db", "d");
        let positions: Vec<(usize, &str)> = labels
            .iter()
            .map(|candidate| (candidate.matched.position.column, candidate.label.as_str()))
            .collect();
        assert_eq!(positions, [(3, "a"), (9, "a")]);
    }

    #[test]
    fn full_query_shows_non_previewable_targets_and_skips_the_autojump_target() {
        let screen = Screen::from_capture("dt draw_line width dt", 80, 1);
        let mut matches = find_matches(&screen, &Query::new("dt").unwrap(), CaseMode::Smart);
        sort_by_cursor(&mut matches, Point::default(), screen.width);
        let (labels, autojump) = selection_labels(&matches, "abc", "abc").unwrap();

        assert_eq!(matches.len(), 3);
        assert!(autojump);
        assert_eq!(matches[0].position.column, 0);
        let positions: Vec<(usize, &str)> = labels
            .iter()
            .map(|candidate| (candidate.matched.position.column, candidate.label.as_str()))
            .collect();
        assert_eq!(positions, [(15, "a"), (19, "b")]);
    }

    #[test]
    fn autojump_uses_safe_labels_for_the_remaining_targets() {
        let screen = Screen::from_capture("dt dt dt", 80, 1);
        let matches = find_matches(&screen, &Query::new("dt").unwrap(), CaseMode::Smart);
        let (labels, autojump) = selection_labels(
            &matches,
            crate::labels::DEFAULT_LABELS,
            crate::labels::DEFAULT_SAFE_LABELS,
        )
        .unwrap();

        assert!(autojump);
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].label, "s");
        assert_eq!(labels[1].label, "f");
    }

    #[test]
    fn exceeding_safe_capacity_labels_all_targets_without_autojump() {
        let text = "dt ".repeat(19);
        let screen = Screen::from_capture(&text, 80, 1);
        let matches = find_matches(&screen, &Query::new("dt").unwrap(), CaseMode::Smart);
        let (labels, autojump) = selection_labels(
            &matches,
            crate::labels::DEFAULT_LABELS,
            crate::labels::DEFAULT_SAFE_LABELS,
        )
        .unwrap();

        assert!(!autojump);
        assert_eq!(labels.len(), 19);
        assert_eq!(labels[0].matched.position.column, 0);
        assert_eq!(labels[0].label, "s");
        assert_eq!(labels[1].label, "f");
    }

    #[test]
    fn cursor_position_preserves_grapheme_coordinates_for_autojump_restore() {
        let screen = Screen::from_capture("a中b\n\n", 80, 2);
        assert_eq!(
            cursor_position(&screen, Point { x: 3, y: 0 }),
            Position {
                row: 0,
                column: 2,
                x: 3,
                y: 0,
            }
        );
        assert_eq!(cursor_position(&screen, Point { x: 0, y: 1 }).column, 0);
    }

    #[test]
    fn redraws_atomically_without_clearing_regular_frames() {
        let screen = Screen::from_capture("alpha\n", 20, 2);
        let options = UiOptions {
            labels: String::new(),
            safe_labels: String::new(),
            case_mode: CaseMode::Smart,
            label_style: Style::default(),
            match_style: Style::default(),
            status_style: Style::default(),
        };
        let render = |clear| {
            let mut output = Vec::new();
            draw_to(
                &mut output,
                &screen,
                (20, 2),
                Frame {
                    query: "a",
                    clear,
                    ..Default::default()
                },
                &options,
            )
            .unwrap();
            String::from_utf8(output).unwrap()
        };

        let initial = render(true);
        assert!(initial.contains("\u{1b}[2J"));
        assert!(initial.contains("\u{1b}[?2026h"));
        assert!(initial.contains("\u{1b}[?2026l"));

        let redraw = render(false);
        assert!(!redraw.contains("\u{1b}[2J"));
        assert!(redraw.contains("\u{1b}[?2026h"));
        assert!(redraw.contains("\u{1b}[?2026l"));
    }

    #[test]
    fn draws_the_autojump_cursor_inside_the_popup() {
        let screen = Screen::from_capture("alpha\nbeta\n", 20, 2);
        let options = UiOptions {
            labels: String::new(),
            safe_labels: String::new(),
            case_mode: CaseMode::Smart,
            label_style: Style::default(),
            match_style: Style::default(),
            status_style: Style::default(),
        };
        let mut output = Vec::new();
        draw_to(
            &mut output,
            &screen,
            (20, 2),
            Frame {
                cursor: Some(Point { x: 3, y: 1 }),
                ..Default::default()
            },
            &options,
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();

        assert!(output.contains("\u{1b}[2;4H\u{1b}[?25h"));
    }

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
