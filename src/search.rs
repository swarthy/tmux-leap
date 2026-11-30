use std::collections::BTreeMap;

use unicode_segmentation::UnicodeSegmentation;

use crate::{
    Result,
    screen::{Point, Position, Screen},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CaseMode {
    #[default]
    Smart,
    Sensitive,
    Insensitive,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Query {
    pub(crate) graphemes: Vec<String>,
}

impl Query {
    pub fn new(input: &str) -> Result<Self> {
        let graphemes: Vec<String> = input.graphemes(true).map(ToOwned::to_owned).collect();
        if !(1..=2).contains(&graphemes.len()) {
            return Err(crate::Error::new(
                "search query must contain one or two Unicode graphemes",
            ));
        }
        if graphemes.iter().any(|grapheme| {
            grapheme == "\n"
                || grapheme == "\r"
                || grapheme.chars().any(|character| character.is_control())
        }) {
            return Err(crate::Error::new(
                "search query contains a control character",
            ));
        }
        Ok(Self { graphemes })
    }

    pub fn len(&self) -> usize {
        self.graphemes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.graphemes.is_empty()
    }

    fn is_case_sensitive(&self, mode: CaseMode) -> bool {
        match mode {
            CaseMode::Sensitive => true,
            CaseMode::Insensitive => false,
            CaseMode::Smart => self
                .graphemes
                .iter()
                .any(|grapheme| grapheme.chars().any(char::is_uppercase)),
        }
    }

    fn folded(&self) -> Vec<String> {
        self.graphemes
            .iter()
            .map(|grapheme| grapheme.to_lowercase())
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Match {
    pub position: Position,
    pub width: u16,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairMatch {
    pub matched: Match,
    pub group: String,
    pub previewable: bool,
}

pub fn find_pair_matches(screen: &Screen, query: &Query, mode: CaseMode) -> Vec<PairMatch> {
    if query.len() != 1 {
        return Vec::new();
    }
    let sensitive = query.is_case_sensitive(mode);
    find_matches(screen, query, mode)
        .into_iter()
        .filter_map(|mut matched| {
            let line = &screen.lines[matched.position.row];
            let first = &line.graphemes[matched.position.column];
            let second = line.graphemes.get(matched.position.column + 1)?;
            let previous = matched
                .position
                .column
                .checked_sub(1)
                .and_then(|column| line.graphemes.get(column));
            let previewable = !first.text.chars().any(char::is_whitespace)
                && (previous.is_none_or(|grapheme| is_delimiter(&grapheme.text))
                    || is_delimiter(&first.text)
                    || is_delimiter(&second.text));
            matched.width = matched.width.saturating_add(second.width);
            let group = if sensitive {
                second.text.clone()
            } else {
                second.text.to_lowercase()
            };
            Some(PairMatch {
                matched,
                group,
                previewable,
            })
        })
        .collect()
}

fn is_delimiter(grapheme: &str) -> bool {
    !grapheme.is_empty()
        && grapheme
            .chars()
            .all(|character| character.is_ascii() && !character.is_ascii_alphabetic())
}

pub fn group_pair_matches(matches: Vec<PairMatch>) -> BTreeMap<String, Vec<PairMatch>> {
    let mut groups = BTreeMap::<String, Vec<PairMatch>>::new();
    for matched in matches {
        groups
            .entry(matched.group.clone())
            .or_default()
            .push(matched);
    }
    groups
}

pub fn find_matches(screen: &Screen, query: &Query, mode: CaseMode) -> Vec<Match> {
    let sensitive = query.is_case_sensitive(mode);
    let folded_query = query.folded();
    let mut matches = Vec::new();

    for (row, line) in screen.lines.iter().enumerate() {
        if query.len() > line.graphemes.len() {
            continue;
        }
        for column in 0..=line.graphemes.len() - query.len() {
            let found = line.graphemes[column..column + query.len()]
                .iter()
                .enumerate()
                .all(|(index, grapheme)| {
                    if sensitive {
                        grapheme.text == query.graphemes[index]
                    } else {
                        grapheme.text.to_lowercase() == folded_query[index]
                    }
                });
            if found {
                let start = &line.graphemes[column];
                matches.push(Match {
                    position: Position {
                        row,
                        column,
                        x: start.x,
                        y: row as u16,
                    },
                    width: line.graphemes[column..column + query.len()]
                        .iter()
                        .map(|grapheme| grapheme.width)
                        .sum(),
                });
            }
        }
    }

    matches
}

pub fn sort_by_cursor(matches: &mut [Match], cursor: Point, screen_width: u16) {
    matches.sort_by_key(|matched| cursor_distance(matched, cursor, screen_width));
}

pub fn sort_pairs_by_cursor(matches: &mut [PairMatch], cursor: Point, screen_width: u16) {
    matches.sort_by_key(|matched| cursor_distance(&matched.matched, cursor, screen_width));
}

fn cursor_distance(matched: &Match, cursor: Point, screen_width: u16) -> (u32, usize, usize) {
    let horizontal = matched.position.x.abs_diff(cursor.x) as u32;
    let vertical = matched.position.y.abs_diff(cursor.y) as u32;
    (
        vertical * screen_width as u32 + horizontal,
        matched.position.row,
        matched.position.column,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(text: &str) -> Screen {
        Screen::from_capture(text, 80, text.lines().count().max(1) as u16)
    }

    fn columns(matches: &[Match]) -> Vec<usize> {
        matches
            .iter()
            .map(|matched| matched.position.column)
            .collect()
    }

    #[test]
    fn finds_overlapping_ascii_matches() {
        let matches = find_matches(
            &screen("aaaa\n"),
            &Query::new("aa").unwrap(),
            CaseMode::Smart,
        );
        assert_eq!(columns(&matches), [0, 1, 2]);
    }

    #[test]
    fn finds_cyrillic_and_two_graphemes() {
        let matches = find_matches(
            &screen("мир и МИР\n"),
            &Query::new("ир").unwrap(),
            CaseMode::Smart,
        );
        assert_eq!(columns(&matches), [1, 7]);
    }

    #[test]
    fn smart_case_handles_cyrillic() {
        let insensitive = find_matches(
            &screen("мир и МИР\n"),
            &Query::new("ми").unwrap(),
            CaseMode::Smart,
        );
        assert_eq!(columns(&insensitive), [0, 6]);

        let sensitive = find_matches(
            &screen("мир и МИР\n"),
            &Query::new("МИ").unwrap(),
            CaseMode::Smart,
        );
        assert_eq!(columns(&sensitive), [6]);
    }

    #[test]
    fn smart_case_handles_latin() {
        let insensitive = find_matches(
            &screen("The tall tree\nTOP tip\n"),
            &Query::new("t").unwrap(),
            CaseMode::Smart,
        );
        assert_eq!(insensitive.len(), 5);
        let sensitive = find_matches(
            &screen("The tall tree\nTOP tip\n"),
            &Query::new("T").unwrap(),
            CaseMode::Smart,
        );
        assert_eq!(sensitive.len(), 2);
    }

    #[test]
    fn explicit_case_modes_override_smart_case() {
        let screen = screen("aA\n");
        assert_eq!(
            find_matches(&screen, &Query::new("A").unwrap(), CaseMode::Insensitive).len(),
            2
        );
        assert_eq!(
            find_matches(&screen, &Query::new("a").unwrap(), CaseMode::Sensitive).len(),
            1
        );
    }

    #[test]
    fn handles_combining_cjk_and_emoji() {
        let screen = screen("xe\u{301} 中文 👩\u{200d}💻 y\n");
        let combining = find_matches(&screen, &Query::new("e\u{301}").unwrap(), CaseMode::Smart);
        assert_eq!(combining[0].position.x, 1);
        assert_eq!(combining[0].width, 1);

        let cjk = find_matches(&screen, &Query::new("中文").unwrap(), CaseMode::Smart);
        assert_eq!(cjk[0].position.x, 3);
        assert_eq!(cjk[0].width, 4);

        let emoji = find_matches(
            &screen,
            &Query::new("👩\u{200d}💻").unwrap(),
            CaseMode::Smart,
        );
        assert_eq!(emoji[0].position.x, 8);
        assert_eq!(emoji[0].width, 2);
    }

    #[test]
    fn calculates_coordinates_on_wrapped_rows() {
        let screen = Screen::from_capture("aaaa\na中a\nxyz\n", 4, 3);
        let matches = find_matches(&screen, &Query::new("中").unwrap(), CaseMode::Smart);
        assert_eq!(
            matches[0].position,
            Position {
                row: 1,
                column: 1,
                x: 1,
                y: 1
            }
        );
    }

    #[test]
    fn sorts_matches_by_cursor_distance_with_stable_ties() {
        let screen = screen("a a a\na a a\n");
        let mut matches = find_matches(&screen, &Query::new("a").unwrap(), CaseMode::Smart);
        sort_by_cursor(&mut matches, Point { x: 2, y: 0 }, 80);
        assert_eq!(
            matches[0].position,
            Position {
                row: 0,
                column: 2,
                x: 2,
                y: 0
            }
        );
        assert_eq!(
            matches[1].position,
            Position {
                row: 0,
                column: 0,
                x: 0,
                y: 0
            }
        );
        assert_eq!(
            matches[2].position,
            Position {
                row: 0,
                column: 4,
                x: 4,
                y: 0
            }
        );
    }

    #[test]
    fn accepts_search_special_characters() {
        for query in [";", " ", "'", "\"", "\\", "$", "#"] {
            let screen = screen(&format!("x{query}y\n"));
            assert_eq!(
                find_matches(&screen, &Query::new(query).unwrap(), CaseMode::Smart).len(),
                1,
                "query {query:?}"
            );
        }
    }

    #[test]
    fn finds_pairs_and_applies_the_standard_preview_filter() {
        let screen = screen("draw_line width foo:bar\n");
        let draw = find_pair_matches(&screen, &Query::new("d").unwrap(), CaseMode::Smart);
        assert_eq!(draw.len(), 2);
        let draw_line = draw.iter().find(|matched| matched.group == "r").unwrap();
        let width = draw.iter().find(|matched| matched.group == "t").unwrap();
        assert!(draw_line.previewable);
        assert!(!width.previewable);
        assert_eq!(width.matched.width, 2);

        let colon = find_pair_matches(&screen, &Query::new(":").unwrap(), CaseMode::Smart);
        assert_eq!(colon.len(), 1);
        assert!(colon[0].previewable);

        let whitespace = find_pair_matches(&screen, &Query::new(" ").unwrap(), CaseMode::Smart);
        assert!(whitespace.iter().all(|matched| !matched.previewable));
    }

    #[test]
    fn groups_pairs_by_the_case_folded_second_grapheme() {
        let groups = group_pair_matches(find_pair_matches(
            &screen("aA ab Aa\n"),
            &Query::new("a").unwrap(),
            CaseMode::Smart,
        ));
        assert_eq!(groups["a"].len(), 2);
        assert_eq!(groups["b"].len(), 1);
    }

    #[test]
    fn rejects_invalid_queries() {
        assert!(Query::new("").is_err());
        assert!(Query::new("abc").is_err());
        assert!(Query::new("\n").is_err());
    }
}
