mod common;

use common::TmuxServer;
use tmux_leap::search::{CaseMode, Query, find_matches};

#[test]
fn moves_to_ascii_unicode_wrapped_and_special_character_matches() {
    let cases = vec![
        (
            "alpha beta\ngamma delta\nepsilon zeta\neta theta tq\n".to_owned(),
            "tq".to_owned(),
            "tq".to_owned(),
        ),
        (
            "\nalpha beta\n\ngamma delta tgt\n".to_owned(),
            "tg".to_owned(),
            "tgt".to_owned(),
        ),
        (
            format!("top\n{}tWRAP end\n", "aaaa ".repeat(9)),
            "tW".to_owned(),
            "tWRAP".to_owned(),
        ),
        (
            "at ⚠\u{fe0f} warn\n✔\u{fe0f} done 👨\u{200d}💻 e\u{301} tq\n".to_owned(),
            "tq".to_owned(),
            "tq".to_owned(),
        ),
        (
            "ab 中x 中y\n".to_owned(),
            "中y".to_owned(),
            "中y".to_owned(),
        ),
        (
            "e\u{301}a xe\u{301} e\u{301}b\n".to_owned(),
            "e\u{301}b".to_owned(),
            "e\u{301}b".to_owned(),
        ),
        (
            format!("{} t\nfoo\n", "a".repeat(38)),
            "t".to_owned(),
            "t".to_owned(),
        ),
        (
            ";1 x;2 ;mark\n".to_owned(),
            ";m".to_owned(),
            ";mark".to_owned(),
        ),
        (
            "\\1 x\\2 \\mark\n".to_owned(),
            "\\m".to_owned(),
            "\\mark".to_owned(),
        ),
        (
            "x \u{1f1ec}\u{1f1e7} \u{1f1e8}\u{1f1e6} end\n".to_owned(),
            "\u{1f1e8}\u{1f1e6}".to_owned(),
            "\u{1f1e8}\u{1f1e6}".to_owned(),
        ),
    ];

    for (content, query, expected) in cases {
        let server = TmuxServer::new();
        let pane = server.start(&content, &expected, 40, 8);
        server.copy_mode(&pane);
        let client = server.client();
        let snapshot = client.snapshot(&pane).unwrap();
        let matches = find_matches(
            &snapshot.screen,
            &Query::new(&query).unwrap(),
            CaseMode::Smart,
        );
        assert_eq!(matches.len(), 1, "content {content:?}, query {query:?}");
        let position = matches[0].position;
        client.move_to(&snapshot, position).unwrap();
        let after = client.snapshot(&pane).unwrap();
        assert_eq!(after.cursor.y, position.y);
        if !server.run(&["-V"]).starts_with("tmux 3.2") {
            assert_eq!(after.cursor.x, position.x);
        }
        let copied = server.text_under_cursor(&pane);
        assert!(
            copied.starts_with(&expected),
            "content {content:?}, query {query:?}, copied {copied:?}"
        );
    }
}

#[test]
fn preserves_scrolled_view_and_cursor_coordinates() {
    let server = TmuxServer::new();
    let content: String = (1..=60)
        .map(|line| format!("line {line} target{line:02}\n"))
        .collect();
    let pane = server.start(&content, "target60", 40, 8);
    server.copy_mode(&pane);
    server.run(&["send-keys", "-X", "-t", &pane, "-N", "10", "scroll-up"]);

    let client = server.client();
    let snapshot = client.snapshot(&pane).unwrap();
    assert_eq!(snapshot.scroll_position, 10);
    let matches = find_matches(
        &snapshot.screen,
        &Query::new("47").unwrap(),
        CaseMode::Smart,
    );
    assert_eq!(matches.len(), 2);
    let position = matches[1].position;
    assert_eq!(position.row, 3);
    client.move_to(&snapshot, position).unwrap();

    let after = client.snapshot(&pane).unwrap();
    assert_eq!(after.scroll_position, 10);
    assert_eq!((after.cursor.x, after.cursor.y), (position.x, position.y));
    assert_eq!(server.text_under_cursor(&pane), "47");
}

#[test]
fn works_in_split_and_zoomed_panes() {
    let server = TmuxServer::new();
    let left = server.start("left pane\n", "left", 80, 12);
    server.run(&["split-window", "-h", "-t", &left, "sleep 300"]);
    let right = server.run(&["display-message", "-p", "#{pane_id}"]);
    let right = right.trim().to_owned();
    assert_ne!(left, right);
    server.respawn(&right, "right zz target\n", "zz target");
    server.copy_mode(&right);

    let client = server.client();
    let split = client.snapshot(&right).unwrap();
    assert!(split.pane_left > 0);
    assert!(split.screen.width < 80);
    let matches = find_matches(&split.screen, &Query::new("zz").unwrap(), CaseMode::Smart);
    client.move_to(&split, matches[0].position).unwrap();
    assert_eq!(server.text_under_cursor(&right), "zz target");

    server.run(&["resize-pane", "-Z", "-t", &right]);
    server.copy_mode(&right);
    let zoomed = client.snapshot(&right).unwrap();
    assert_eq!(zoomed.pane_left, 0);
    assert_eq!(zoomed.screen.width, 80);
    let matches = find_matches(&zoomed.screen, &Query::new("zz").unwrap(), CaseMode::Smart);
    client.move_to(&zoomed, matches[0].position).unwrap();
    assert_eq!(server.text_under_cursor(&right), "zz target");
}
