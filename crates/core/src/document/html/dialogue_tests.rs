//! Dialogue lines kept together when the book's CSS is ignored (issue #256).

use super::book_css_tests::{lay_out, open, word, words};

/// How far below "un" the word "deux" is.
fn drop(body: &str, ignore: bool) -> i32 {
    let page = lay_out("", body, "", ignore);
    word(&page, "deux").position.y - word(&page, "un").position.y
}

/// The same, with no blank between the two lines.
fn line() -> i32 {
    drop("<p>un<br/>deux</p>", true)
}

fn pair(first: &str, second: &str) -> String {
    format!("<p>{first} un</p>\n  <p>{second} deux</p>")
}

#[test]
fn a_dialogue_line_sticks_to_the_one_before() {
    for (first, second) in [
        ("—", "—"),
        ("–", "―"),
        ("-", "-"),
        ("«", "—"),
        ("“", "—"),
        ("„", "–"),
        ("\"", "—"),
        ("&quot;", "&mdash;"),
        ("&#160;—", "\u{a0}\u{202f}&#x2014;"),
        ("<i>—</i>", r#"<span><a id="p3"></a> <b>—</b></span>"#),
    ] {
        assert_eq!(drop(&pair(first, second), true), line(), "{first} {second}");
    }
}

#[test]
fn the_blank_stays_elsewhere() {
    for (first, second) in [
        ("Il", "—"),
        ("—", "Il"),
        ("—", "«"),
        ("—", "-ci"),
        ("-ci", "—"),
    ] {
        assert!(
            drop(&pair(first, second), true) > line(),
            "{first} {second}"
        );
    }
}

#[test]
fn something_between_two_lines_keeps_them_apart() {
    for between in [
        "<p></p>",
        "<p>&#160;</p>",
        r#"<img src="i.svg"/>"#,
        r#"<p><img src="i.svg"/></p>"#,
        "<br/>",
        "* * *",
    ] {
        let body = format!("<p>— un</p>{between}<p>— deux</p>");
        assert!(drop(&body, true) > line(), "{between}");
    }
    for body in [
        "<div>— un</div><p>— deux</p>",
        "<p>— un</p><blockquote>— deux</blockquote>",
    ] {
        assert!(drop(body, true) > line(), "{body}");
    }
}

#[test]
fn the_book_style_decides_when_it_is_applied() {
    assert_eq!(
        drop(&pair("—", "—"), false),
        drop(&pair("Il", "Elle"), false)
    );
    assert!(drop(&pair("—", "—"), false) > line());
}

#[test]
fn an_exchange_goes_on_across_pages() {
    let body = "<p>— un</p>".repeat(100);
    let (_dir, mut doc) = open("", &body, "", true);
    let pages = doc.build_pages();
    assert!(pages.len() > 1);
    let rows: Vec<Vec<i32>> = pages
        .iter()
        .map(|page| {
            words(page)
                .iter()
                .filter(|word| word.text == "un")
                .map(|word| word.position.y)
                .collect()
        })
        .collect();
    assert_eq!(rows.iter().map(Vec::len).sum::<usize>(), 100);
    // No blank at the top of the following pages either.
    assert!(rows[1..].iter().all(|page| page[0] == rows[1][0]));
    assert!(rows[1][0] <= rows[0][0]);
    for page in &rows {
        assert!(page.windows(2).all(|pair| pair[1] - pair[0] == line()));
    }
}
