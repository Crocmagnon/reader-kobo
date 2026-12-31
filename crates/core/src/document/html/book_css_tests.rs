//! What is left of a book's CSS when it is ignored (issue #243, rule shared with reader-xteink).

use super::css::CssParser;
use super::layout::{DrawCommand, FontKind, FontStyle, FontWeight, ImageCommand, TextCommand};
use super::style::StyleSheet;
use super::HtmlDocument;
use crate::document::Document;
use crate::reader_hub::test_support::TempDir;
use std::fs;
use std::path::Path;

const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"/>"#;

pub(super) fn lay_out(head: &str, body: &str, linked: &str, ignore: bool) -> Vec<DrawCommand> {
    open(head, body, linked, ignore)
        .1
        .build_pages()
        .into_iter()
        .flatten()
        .collect()
}

/// The document, and the directory it lives in.
pub(super) fn open(head: &str, body: &str, linked: &str, ignore: bool) -> (TempDir, HtmlDocument) {
    // One directory per test: they run side by side.
    let test = std::thread::current()
        .name()
        .unwrap_or_default()
        .replace("::", "-");
    let dir = TempDir::new(&test);
    fs::write(dir.join("book.css"), linked).unwrap();
    fs::write(dir.join("i.svg"), SVG).unwrap();
    let path = dir.join("a.html");
    let markup = format!(
        r#"<html><head><link rel="stylesheet" href="book.css"/>{head}</head><body>{body}</body></html>"#
    );
    fs::write(&path, markup).unwrap();
    let mut doc = HtmlDocument::new(&path).unwrap();
    doc.load_test_fonts();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // As for a book, plus `html.css` to hide the head this document has in its page.
    doc.set_viewer_stylesheet(root.join("css/html.css"));
    doc.set_user_stylesheet(root.join("css/epub.css"));
    doc.set_ignore_document_css(ignore);
    (dir, doc)
}

pub(super) fn words(commands: &[DrawCommand]) -> Vec<&TextCommand> {
    commands
        .iter()
        .filter_map(|command| match command {
            DrawCommand::Text(text) => Some(text),
            _ => None,
        })
        .collect()
}

pub(super) fn word<'a>(commands: &'a [DrawCommand], text: &str) -> &'a TextCommand {
    words(commands)
        .into_iter()
        .find(|word| word.text == text)
        .unwrap_or_else(|| panic!("{text:?} is not shown"))
}

fn ignored(css: &str, body: &str) -> Vec<DrawCommand> {
    let head = format!(r#"<style type="text/css">{css}</style>"#);
    lay_out(&head, body, "", true)
}

/// Whether the word is drawn with other glyphs than without any style.
fn other_glyphs(word: &TextCommand) -> bool {
    let plain = lay_out("", &format!("<p>{}</p>", word.text), "", true);
    format!("{:?}", word.plan) != format!("{:?}", words(&plain)[0].plan)
}

#[test]
fn emphasis_comes_from_the_style_block_and_the_linked_sheet() {
    let page = lay_out(
        r#"<style type="text/css">p.sgc-1 {font-style:italic}</style>"#,
        r#"<p class="sgc-1">dragon</p><p class="b">gras</p>"#,
        ".b { font-weight: bold }",
        true,
    );
    assert!(matches!(
        word(&page, "dragon").font_style,
        FontStyle::Italic
    ));
    assert!(matches!(word(&page, "gras").font_weight, FontWeight::Bold));
}

#[test]
fn a_style_block_without_a_type_counts() {
    let page = lay_out(
        "<style>p {font-style:oblique}</style>",
        "<p>a</p>",
        "",
        true,
    );
    assert!(matches!(word(&page, "a").font_style, FontStyle::Italic));
}

#[test]
fn layout_and_fonts_of_the_book_stay_ignored() {
    let css = "p { margin: 3em 4em; text-indent: 5em; text-align: right; font-size: 2em; \
               font-family: monospace; font-style: italic }";
    let plain = ignored("", "<p>un deux</p>");
    let styled = ignored(css, "<p>un deux</p>");
    let inline = ignored("", &format!(r#"<p style="{css}">un deux</p>"#));
    for page in [styled, inline] {
        let (a, b) = (word(&plain, "un"), word(&page, "un"));
        assert!(matches!(b.font_style, FontStyle::Italic));
        assert_eq!(b.position, a.position);
        assert_eq!(b.font_size, a.font_size);
        assert_eq!(b.font_kind, FontKind::Serif);
    }
}

#[test]
fn weights_in_numbers_and_relative_keywords() {
    let page = ignored(
        ".a {font-weight:600} .b {font-weight:500} .c {font-weight:bolder} .d {font-weight:lighter}",
        r#"<p><span class="a">a</span> <b class="b">b</b> <span class="c">c</span> <b class="d">d</b></p>"#,
    );
    for (text, weight) in [
        ("a", FontWeight::Bold),
        ("b", FontWeight::Normal),
        ("c", FontWeight::Bold),
        ("d", FontWeight::Normal),
    ] {
        assert!(
            matches!(
                (word(&page, text).font_weight, weight),
                (FontWeight::Bold, FontWeight::Bold) | (FontWeight::Normal, FontWeight::Normal)
            ),
            "{text}"
        );
    }
}

#[test]
fn the_book_can_remove_an_emphasis() {
    let page = ignored(
        "i.n, .i span {font-style:normal} b {font-weight:normal} .v {font-variant:small-caps} \
         .v span {font-variant:normal}",
        r#"<p><i class="n">a</i> <b>b</b> <span class="i" style="font-style:italic">c <span>d</span></span>
        <span class="v">easel <span>fable</span></span></p>"#,
    );
    assert!(matches!(word(&page, "a").font_style, FontStyle::Normal));
    assert!(matches!(word(&page, "b").font_weight, FontWeight::Normal));
    assert!(matches!(word(&page, "c").font_style, FontStyle::Italic));
    assert!(matches!(word(&page, "d").font_style, FontStyle::Normal));
    assert!(other_glyphs(word(&page, "easel")));
    assert!(!other_glyphs(word(&page, "fable")));
}

#[test]
fn small_caps_apply() {
    let body = r#"<p class="v">abc</p><div class="c"><p>def</p></div><p class="o">123</p>"#;
    let css = ".v {font-variant:small-caps} .c {font-variant-caps:all-small-caps} \
               .o {font-variant: oldstyle-nums}";
    for ignore in [true, false] {
        let head = format!(r#"<style type="text/css">{css}</style>"#);
        let page = lay_out(&head, body, "", ignore);
        assert!(other_glyphs(word(&page, "abc")), "{ignore}");
        assert!(other_glyphs(word(&page, "def")), "{ignore}");
        assert_eq!(other_glyphs(word(&page, "123")), !ignore);
    }
}

#[test]
fn hidden_text_stays_hidden_and_doubled_note_calls_show_once() {
    let page = ignored(
        ".apnb {display:none} .apnb, .apnbEpub2 {vertical-align:70%} .h {visibility:hidden} \
         .blk {display:block}",
        r#"<p>mot<a class="apnb">7</a><a class="apnbEpub2">8</a> <span class="h">cache</span>
        <span class="blk">suite</span></p>"#,
    );
    let shown: Vec<&str> = words(&page).iter().map(|w| w.text.as_str()).collect();
    assert_eq!(shown, ["mot", "8", "suite"]);
    let (text, call) = (word(&page, "mot"), word(&page, "8"));
    assert_eq!(call.font_size, (text.font_size as f32 * 0.83) as u32);
    assert!(call.position.y < text.position.y);
    assert_eq!(word(&page, "suite").position.y, text.position.y);
}

fn shown(commands: &[DrawCommand]) -> Vec<&str> {
    words(commands).iter().map(|w| w.text.as_str()).collect()
}

#[test]
fn display_and_visibility_hide_separately() {
    let page = ignored(
        ".d {display:none} .v {visibility:hidden} p span.show {display:block} \
         p span.see {visibility:visible}",
        r#"<p><span class="d see">a</span> <span class="v show">b</span> <span class="d show">c</span>
        <span class="v see">d</span> <span class="d" style="display:inline">e</span>
        <span class="v" style="visibility:visible">f</span></p>"#,
    );
    assert_eq!(shown(&page), ["c", "d", "e", "f"]);
    // The book cancels its own `none` without imposing its `block`.
    assert_eq!(word(&page, "c").position.y, word(&page, "f").position.y);
}

#[test]
fn the_book_cannot_show_what_the_reader_hides() {
    let page = ignored(
        "aside {display:block !important} head {display:block}",
        r#"<p>a</p><aside epub:type="footnote" style="display:block">note</aside>"#,
    );
    assert_eq!(shown(&page), ["a"]);
}

#[test]
fn superscripts_and_subscripts_are_reduced_once() {
    let page = ignored(
        ".up {vertical-align:super; font-size:50%} .down {vertical-align:-2px} \
         .no {vertical-align:top} .zero {vertical-align:0%}",
        r##"<p>x <sup>a</sup> <sup><span class="up">b</span></sup> <span class="up"><sup>c</sup></span>
        <span class="up"><span class="up">d</span></span> <a class="up" epub:type="noteref" href="#n">e</a>
        <sup class="up">f</sup> <span class="down">g</span> <span class="no">h</span>
        <span class="zero">i</span></p>"##,
    );
    let size = word(&page, "x").font_size;
    for text in ["a", "b", "c", "d", "e", "f", "g"] {
        assert_eq!(
            word(&page, text).font_size,
            word(&page, "a").font_size,
            "{text}"
        );
    }
    assert!(word(&page, "a").font_size < size);
    assert!(word(&page, "g").position.y > word(&page, "x").position.y);
    for text in ["h", "i"] {
        assert_eq!(word(&page, text).font_size, size, "{text}");
        assert_eq!(word(&page, text).position.y, word(&page, "x").position.y);
    }
}

#[test]
fn the_book_has_no_drop_cap() {
    let page = ignored(
        "p::first-letter {font-size:3em; float:left}",
        "<p>Lettre</p>",
    );
    assert_eq!(words(&page).len(), 1);
}

#[test]
fn images_keep_the_size_their_style_attribute_gives() {
    let body = r#"<p><img src="i.svg" style="width:50%; margin-left:3em"/></p>"#;
    let width = |ignore| {
        lay_out("", body, "", ignore)
            .iter()
            .find_map(|command| match command {
                DrawCommand::Image(ImageCommand { rect, .. }) => Some(rect.width()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(width(true), width(false));
}

#[test]
fn text_offsets_do_not_depend_on_the_book_css() {
    let head = r#"<style type="text/css">span {display:block; font-style:italic}</style>"#;
    let body = "<p>un <span>deux</span> trois</p>";
    let offsets = |commands: &[DrawCommand]| -> Vec<(String, usize)> {
        words(commands)
            .iter()
            .map(|w| (w.text.clone(), w.offset))
            .collect()
    };
    assert_eq!(
        offsets(&lay_out(head, body, "", true)),
        offsets(&lay_out(head, body, "", false))
    );
}

macro_rules! text_stays_shown {
    ($($name:ident: $css:expr,)*) => {$(
        #[test]
        fn $name() {
            assert_eq!(shown(&ignored($css, "<p>texte</p>")), ["texte"]);
        }
    )*};
}

text_stays_shown! {
    an_accented_class_alone: ".caché {display:none}",
    an_accented_class_against_the_brace: ".résumé{display:none}",
    a_comma_before_the_brace: ".z, {display:none}",
    an_attribute_flag: r#"a[type="x" i] {display:none}"#,
    a_comma_inside_an_unknown_operator: r#"a[href^="x,y"] {display:none}"#,
    a_namespaced_tag: "svg|p {display:none}",
    a_comma_inside_nested_parentheses: ".x :is(:not(.a), .b, p) {display:none}",
    a_percentage_as_selector: "50% {display:none}",
    a_block_without_selector: "{display:none}",
    a_brace_in_a_comment_of_a_media_block: "@media print {/* } */ p{display:none}}",
    rules_after_a_brace_in_a_comment_stay_in_their_media_block:
        "@media print {/* } */ span{} p{display:none}}",
}

#[test]
fn an_accented_class_hides_its_element_only() {
    let page = ignored(
        ".caché {display:none}",
        r#"<p class="caché">a</p><p class="cach">b</p><p>c</p>"#,
    );
    assert_eq!(shown(&page), ["b", "c"]);
}

#[test]
fn a_byte_order_mark_does_not_cost_the_first_rule() {
    let page = lay_out("", "<p>a</p>", "\u{feff}p { font-style: italic }", true);
    assert!(matches!(word(&page, "a").font_style, FontStyle::Italic));
}

/// Where and how large each word and image is drawn.
fn boxes(commands: &[DrawCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            DrawCommand::Text(text) => Some(format!(
                "{} {:?} {}",
                text.text, text.position, text.font_size
            )),
            DrawCommand::Image(image) => Some(format!("image {:?}", image.rect)),
            _ => None,
        })
        .collect()
}

macro_rules! vertical_align_does_nothing {
    ($($name:ident: $css:expr, $body:expr,)*) => {$(
        #[test]
        fn $name() {
            let (css, value) = $css;
            let with = ignored(&format!("{css} {value}"), $body);
            let without = ignored(css, $body);
            assert_eq!(boxes(&with), boxes(&without));
        }
    )*};
}

vertical_align_does_nothing! {
    vertical_align_on_a_paragraph: ("", "p {vertical-align:super}"),
        "<p>un <span>deux</span></p><p>trois</p>",
    vertical_align_on_a_cell: ("", "td {vertical-align:super}"),
        "<table><tr><td>un</td><td>deux</td></tr></table>",
    vertical_align_on_a_div: ("", "div {vertical-align:5px}"),
        "<div>un <span>deux</span></div>",
    vertical_align_on_the_body: ("", "body {vertical-align:2px}"),
        "<p>un deux</p>",
    vertical_align_on_an_image: ("img {height:1em}", "img {vertical-align:-5px}"),
        r#"<p>un <img src="i.svg" style="height:1em"/></p>"#,
}

#[test]
fn an_image_keeps_its_size_and_line_with_vertical_align_in_its_style_attribute() {
    let page = |style: &str| {
        let body = format!(r#"<p>un <img src="i.svg" style="height:1em{style}"/></p>"#);
        boxes(&ignored("", &body))
    };
    assert_eq!(page("; vertical-align:-5px"), page(""));
}

#[test]
fn superscripts_stay_reduced_in_headings_cells_and_raised_blocks() {
    let page = ignored(
        "p.up {vertical-align:super}",
        r#"<h2>titre<sup>a</sup></h2><table><tr><td>case<sub>b</sub></td></tr></table>
        <p class="up">bloc<sup>c</sup></p>"#,
    );
    for (text, call) in [("titre", "a"), ("case", "b"), ("bloc", "c")] {
        let size = word(&page, text).font_size;
        assert_eq!(
            word(&page, call).font_size,
            (size as f32 * 0.83) as u32,
            "{call}"
        );
    }
}

#[test]
fn rules_left_without_declarations_are_dropped() {
    let book = CssParser::new("p {margin: 1em} .a, .b {color: red} i {font-style: normal}").parse();
    let mut stylesheet = StyleSheet::new();
    stylesheet.append_book(book, true);
    assert_eq!(stylesheet.rules.len(), 1);
}
