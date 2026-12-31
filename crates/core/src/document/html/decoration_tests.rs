//! Underlined and struck through text (issue #244).

use super::book_css_tests::{lay_out, open, word, words};
use super::layout::{BackgroundCommand, DrawCommand, TextCommand};
use crate::document::{Document, Location};

/// The lines drawn on a page that has no other decoration.
fn lines(commands: &[DrawCommand]) -> Vec<&BackgroundCommand> {
    commands
        .iter()
        .filter_map(|command| match command {
            DrawCommand::Background(line) => Some(line),
            _ => None,
        })
        .collect()
}

fn under(line: &BackgroundCommand, word: &TextCommand) -> bool {
    line.rect.min.y > word.position.y && line.rect.min.y < word.rect.max.y
}

fn through(line: &BackgroundCommand, word: &TextCommand) -> bool {
    line.rect.max.y < word.position.y && line.rect.min.y > word.rect.min.y
}

fn spans(line: &BackgroundCommand, first: &TextCommand, last: &TextCommand) -> bool {
    line.rect.min.x == first.rect.min.x && line.rect.max.x == last.rect.max.x
}

fn page(body: &str) -> Vec<DrawCommand> {
    lay_out("", body, "", false)
}

#[test]
fn tags_draw_their_line() {
    for tag in ["u", "ins", "s", "del", "strike"] {
        let page = page(&format!("<p>a <{tag}>mot</{tag}> b</p>"));
        let lines = lines(&page);
        let mot = word(&page, "mot");
        assert_eq!(lines.len(), 1, "{tag}");
        assert!(spans(lines[0], mot, mot), "{tag}");
        if matches!(tag, "u" | "ins") {
            assert!(under(lines[0], mot), "{tag}: {:?}", lines[0].rect);
        } else {
            assert!(through(lines[0], mot), "{tag}: {:?}", lines[0].rect);
        }
        assert!(lines[0].rect.height() >= 2, "{tag}");
    }
}

#[test]
fn css_draws_and_removes_lines() {
    for (css, expected) in [
        ("text-decoration: underline", (1, 0)),
        ("text-decoration-line: line-through", (0, 1)),
        ("text-decoration: Underline line-through solid red", (1, 1)),
        ("text-decoration: underline; text-decoration: none", (0, 0)),
        ("text-decoration: underline; text-decoration: red", (0, 0)),
        ("text-decoration: overline", (0, 0)),
    ] {
        let page = page(&format!(r#"<p><span style="{css}">mot</span></p>"#));
        let mot = word(&page, "mot");
        let lines = lines(&page);
        let count = (
            lines.iter().filter(|line| under(line, mot)).count(),
            lines.iter().filter(|line| through(line, mot)).count(),
        );
        assert_eq!(count, expected, "{css}");
        assert_eq!(lines.len(), expected.0 + expected.1, "{css}");
    }
}

#[test]
fn the_book_removes_the_line_of_a_tag() {
    let head = r#"<style type="text/css">u, s {text-decoration: none}</style>"#;
    for ignore in [false, true] {
        let page = lay_out(head, "<p><u>a</u> <s>b</s></p>", "", ignore);
        assert!(lines(&page).is_empty());
    }
}

#[test]
fn lines_stay_when_the_book_css_is_ignored() {
    let page = lay_out(
        r#"<style type="text/css">.u {text-decoration: underline}</style>"#,
        r#"<p><span class="u">a</span> <span style="text-decoration-line: line-through">b</span>
        <span class="s">c</span></p>"#,
        ".s { text-decoration: line-through }",
        true,
    );
    let lines = lines(&page);
    assert_eq!(lines.len(), 3);
    assert!(under(lines[0], word(&page, "a")));
    assert!(through(lines[1], word(&page, "b")));
    assert!(through(lines[2], word(&page, "c")));
}

#[test]
fn the_line_of_a_parent_covers_its_children() {
    let body =
        r#"<p><u>un <i>deux</i> <span style="text-decoration: none">trois</span></u> quatre</p>"#;
    let page = page(body);
    let lines = lines(&page);
    assert_eq!(lines.len(), 1);
    assert!(spans(lines[0], word(&page, "un"), word(&page, "trois")));
}

#[test]
fn a_block_passes_its_line_to_its_text() {
    let page = page(r#"<div style="text-decoration: underline"><p>un deux</p></div><p>trois</p>"#);
    let lines = lines(&page);
    assert_eq!(lines.len(), 1);
    assert!(spans(lines[0], word(&page, "un"), word(&page, "deux")));
}

#[test]
fn a_smaller_child_does_not_move_the_line() {
    let page = page("<p><s>note<sup>12</sup> fin</s></p>");
    let lines = lines(&page);
    assert_eq!(lines.len(), 1);
    assert!(spans(lines[0], word(&page, "note"), word(&page, "fin")));
    assert!(through(lines[0], word(&page, "note")));
}

#[test]
fn two_underlined_words_keep_the_space_between_them_bare() {
    let page = page("<p><u>un</u> <u>deux</u></p>");
    let lines = lines(&page);
    assert_eq!(lines.len(), 2);
    assert!(spans(lines[0], word(&page, "un"), word(&page, "un")));
    assert!(spans(lines[1], word(&page, "deux"), word(&page, "deux")));
}

#[test]
fn each_line_of_a_justified_paragraph_has_one_stroke_from_word_to_word() {
    // Words cut with a hyphen: the dictionaries are not there in tests, so the break is written.
    let cut = r#"<span style="-plato-insert-after: penalty 50 true 1px">anticonsti</span>tutionnellement "#;
    let text = cut.repeat(30);
    let page = page(&format!(
        r#"<p style="text-align: justify; text-indent: 3em"><u>{text}</u></p>"#
    ));
    let words = words(&page);
    let mut baselines: Vec<i32> = words.iter().map(|word| word.position.y).collect();
    baselines.dedup();
    let lines = lines(&page);
    assert!(baselines.len() > 3);
    assert!(words.iter().any(|word| word.text.ends_with('\u{ad}')));
    assert_eq!(lines.len(), baselines.len());
    for (line, baseline) in lines.iter().zip(baselines) {
        let on_line: Vec<_> = words
            .iter()
            .filter(|word| word.position.y == baseline)
            .collect();
        assert!(spans(line, on_line[0], on_line[on_line.len() - 1]));
    }
    // The indent stays bare.
    assert!(lines[0].rect.min.x > lines[1].rect.min.x);
}

#[test]
fn lines_move_nothing() {
    let text = "Un paragraphe assez long pour passer à la ligne, plusieurs fois. ".repeat(60);
    let body = |tag: &str| format!("<p><{tag}>{text}</{tag}></p><p>fin</p>");
    // Tags of the same length as `u` and `del`, so that offsets compare.
    let layout = |tag| {
        let (_dir, mut doc) = open("", &body(tag), "", false);
        doc.build_pages()
            .into_iter()
            .map(|page| {
                words(&page)
                    .iter()
                    .map(|word| (word.offset, word.position, word.rect))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let plain = layout("q");
    assert!(plain.len() > 1);
    assert_eq!(layout("u"), plain);
    assert_eq!(layout("s"), plain);
}

#[test]
fn the_line_is_painted_across_the_space() {
    let (_dir, mut doc) = open("", "<p><u>un deux</u></p>", "", false);
    let commands: Vec<_> = doc.build_pages().into_iter().flatten().collect();
    let (un, deux) = (word(&commands, "un"), word(&commands, "deux"));
    let row = lines(&commands)[0].rect.min.y;
    let (pixmap, _) = doc.pixmap(Location::Exact(0), 1.0, 1).unwrap();
    for x in un.rect.min.x..deux.rect.max.x {
        let index = row as usize * pixmap.width as usize + x as usize;
        assert_eq!(pixmap.data[index], 0, "x = {x}");
    }
}
