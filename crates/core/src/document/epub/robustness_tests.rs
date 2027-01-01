use super::*;
use crate::document::html::HtmlDocument;
use crate::reader_hub::test_support::TempDir;
use std::io::Write;
use zip::write::SimpleFileOptions;

const CONTAINER: &str =
    r#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#;
const PACKAGE: &str = r#"<package><manifest><item id="a" href="a.xhtml"/></manifest>
<spine><itemref idref="a"/></spine></package>"#;

fn epub(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn book(chapter: &str) -> Vec<u8> {
    epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("c.opf", PACKAGE.as_bytes()),
        ("a.xhtml", chapter.as_bytes()),
    ])
}

fn unpack(dir: &TempDir, book: &[u8]) -> Result<EpubDocument, Error> {
    let path = dir.join("book.epub");
    fs::write(&path, book)?;
    EpubDocument::new(&path)
}

fn open(dir: &TempDir, book: &[u8]) -> Result<EpubDocument, Error> {
    let mut doc = unpack(dir, book)?;
    doc.engine.load_test_fonts();
    Ok(doc)
}

/// Opens a book with an engine whose fonts are already loaded, to be taken back afterwards.
fn open_with(dir: &TempDir, book: &[u8], engine: &mut Engine) -> Result<EpubDocument, Error> {
    let mut doc = unpack(dir, book)?;
    std::mem::swap(&mut doc.engine, engine);
    Ok(doc)
}

/// Lays out, draws and reads the first pages, and returns their words.
fn read(doc: &mut EpubDocument, max_pages: usize) -> String {
    let mut words = String::new();
    let Some(mut offset) = doc.resolve_location(Location::Exact(0)) else {
        return words;
    };
    for _ in 0..max_pages {
        doc.pixmap(Location::Exact(offset), 1.0, 1);
        for word in doc
            .words(Location::Exact(offset))
            .map(|(words, _)| words)
            .unwrap_or_default()
        {
            words.push_str(&word.text);
            words.push(' ');
        }
        doc.links(Location::Exact(offset));
        doc.images(Location::Exact(offset));
        match doc.resolve_location(Location::Next(offset)) {
            Some(next) => offset = next,
            None => break,
        }
    }
    words
}

#[test]
fn thousands_of_nested_tags_keep_their_text_readable() {
    // The default stack of the threads that paginate, smaller than the main one.
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            for (open_tag, close_tag) in [
                ("<div>", "</div>"),
                ("<span>", "</span>"),
                ("<ul><li>", "</li></ul>"),
                (r##"<a href="#x">"##, "</a>"),
            ] {
                let chapter = format!(
                    "<html><body>{}<p>bottom</p>{}<p>after</p></body></html>",
                    open_tag.repeat(10_000),
                    close_tag.repeat(10_000)
                );
                let dir = TempDir::new("deep");
                let words = read(&mut open(&dir, &book(&chapter)).unwrap(), 3);
                assert!(
                    words.contains("bottom") && words.contains("after"),
                    "{open_tag}: {words}"
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Lays out every page of a chapter that shows `i.svg`, and counts the images on them.
fn shown_images(chapter: &str, height: u32) -> usize {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="{height}"/>"#);
    let book = epub(&[
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("c.opf", PACKAGE.as_bytes()),
        ("a.xhtml", chapter.as_bytes()),
        ("i.svg", svg.as_bytes()),
    ]);
    let dir = TempDir::new("images");
    let mut doc = open(&dir, &book).unwrap();
    let mut offset = doc.resolve_location(Location::Exact(0)).unwrap();
    let mut images = 0;
    loop {
        images += doc
            .images(Location::Exact(offset))
            .map_or(0, |(images, _)| images.len());
        let Some(next) = doc.resolve_location(Location::Next(offset)) else {
            break;
        };
        offset = next;
    }
    images
}

/// Images taller than a line, several of them on the line that goes to the next page.
#[test]
fn images_among_the_words_of_a_long_paragraph_are_all_shown() {
    for height in [20, 60, 2000] {
        let chapter = format!(
            "<html><body><p>Text {}</p></body></html>",
            r#"<img src="i.svg"/> Text "#.repeat(300)
        );
        assert_eq!(shown_images(&chapter, height), 300, "height {height}");
    }
}

/// A tag never closed makes the tree deeper at each use, far beyond the limit.
#[test]
fn unclosed_images_are_all_shown() {
    for newline in ["", "\n"] {
        let paragraphs =
            format!(r#"<p>Text</p>{newline}<p><img src="i.svg"></p>{newline}"#).repeat(300);
        assert_eq!(
            shown_images(&format!("<html><body>{paragraphs}</body></html>"), 60),
            300,
            "{newline:?}"
        );
    }
}

#[test]
fn a_broken_svg_image_is_left_out() {
    let chapter = r#"<html><body><p>before <img src="i.svg"/> after</p></body></html>"#;
    for svg in ["", "<svg", "<html/>"] {
        let book = epub(&[
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("c.opf", PACKAGE.as_bytes()),
            ("a.xhtml", chapter.as_bytes()),
            ("i.svg", svg.as_bytes()),
        ]);
        let dir = TempDir::new("svg");
        let words = read(&mut open(&dir, &book).unwrap(), 2);
        assert!(
            words.contains("before") && words.contains("after"),
            "{svg:?}: {words}"
        );
    }
}

/// A book using what the reader handles: metadata, both tables of contents, styles, lists, a
/// table, a float, a drop cap, an image, links and a note.
const SAMPLE: [(&str, &str); 7] = [
    ("META-INF/container.xml", CONTAINER),
    (
        "c.opf",
        r#"<?xml version="1.0"?><package><metadata><dc:title>Title &amp; co</dc:title>
<dc:creator>Author</dc:creator><dc:date>2026-01-02</dc:date><dc:subject>A, B</dc:subject>
<meta name="calibre:series" content="S"/><meta name="calibre:series_index" content="2"/></metadata>
<manifest><item id="a" href="a.xhtml"/><item id="b" href="b%20c.xhtml"/><item id="ncx" href="t.ncx"/>
<item id="nav" href="nav.xhtml" properties="nav"/></manifest>
<spine toc="ncx"><itemref idref="a"/><itemref idref="b"/></spine></package>"#,
    ),
    (
        "a.xhtml",
        r##"<?xml version="1.0"?><!DOCTYPE html><html xml:lang="en"><head>
<link rel="stylesheet" href="s.css"/><style type="text/css">p.x { color: #333 }</style></head><body>
<h1 id="h">Chapter &#233;</h1><p class="x" style="margin: 1em 2%">Drop <em>caps</em> and
<a href="b%20c.xhtml#n1" epub:type="noteref"><sup>1</sup></a>, <span class="f">float</span> text.</p>
<ul><li>one</li><li>two<ol><li>three</li></ol></li></ul>
<table><tr><td colspan="2">wide</td></tr><tr><td>a</td><td><img src="i.svg" alt="x"/></td></tr></table>
<hr width="50%"/><pre>pre  formatted
text</pre><!-- comment --><![CDATA[data]]><img src="i.svg"/></body></html>"##,
    ),
    (
        "b c.xhtml",
        r##"<html><body><h2 id="t">Two</h2><p>Supercalifragilisticexpialidocious words.</p>
<aside epub:type="footnote" id="n1"><p><a href="a.xhtml#h">1</a>. A note <img src="i.svg"/></p></aside></body></html>"##,
    ),
    (
        "s.css",
        r#"@import "x.css"; /* c */ html { font-size: 12pt } body > p:first-child::first-letter
{ float: left; font-size: 3em; line-height: 1 } .f { float: right; width: 30%; border: 1px dashed }
ul li + li, h1 ~ p[class|="x"] { text-indent: 1.5em; font-variant: small-caps !important }
table { width: 90% } td { padding: 2px; background: silver } img { max-width: 40px; height: auto }"#,
    ),
    (
        "t.ncx",
        r#"<ncx><navMap><navPoint><navLabel><text>One</text></navLabel><content src="a.xhtml#h"/>
<navPoint><navLabel><text>Two</text></navLabel><content src="b%20c.xhtml#t"/></navPoint></navPoint></navMap></ncx>"#,
    ),
    (
        "i.svg",
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60"><rect width="80" height="60"/></svg>"#,
    ),
];

/// Pseudo-random numbers, the same on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (self.0 >> 33) as usize % limit
    }

    /// Overwrites, removes or repeats a few short runs of bytes.
    fn damage(&mut self, data: &mut Vec<u8>) {
        const MARKUP: &[u8] = b"<>/\"'={}()[];:,.#%!?*+~|@&- \n0159aemptx\0\xc3\xff";
        for _ in 0..1 + self.below(4) {
            if data.is_empty() {
                return;
            }
            let start = self.below(data.len());
            let end = (start + 1 + self.below(12)).min(data.len());
            match self.below(4) {
                0 => data[start] ^= 1 << self.below(8),
                1 => {
                    for byte in &mut data[start..end] {
                        *byte = MARKUP[self.below(MARKUP.len())]
                    }
                }
                2 => {
                    data.drain(start..end);
                }
                _ => {
                    let run = data[start..end].to_vec();
                    data.splice(start..start, run);
                }
            }
        }
    }
}

fn exercise(doc: &mut EpubDocument) {
    (
        doc.title(),
        doc.author(),
        doc.year(),
        doc.publisher(),
        doc.language(),
    );
    (
        doc.series(),
        doc.categories(),
        doc.preview_pixmap(60.0, 80.0, 1),
    );
    read(doc, 8);
    let toc = doc.toc().unwrap_or_default();
    if let Some(offset) = doc.resolve_location(Location::Exact(0)) {
        doc.chapter(offset, &toc);
        doc.chapter_turns(offset, &toc, 2);
        doc.chapter_relative(offset, CycleDir::Next, &toc);
        doc.note_html(offset, "b%20c.xhtml#n1");
    }
    doc.resolve_location(Location::Uri("b%20c.xhtml#t".to_string()));
}

#[test]
fn damaged_books_are_refused_or_read_without_panicking() {
    let dir = TempDir::new("damaged");
    let files: Vec<(&str, &[u8])> = SAMPLE
        .iter()
        .map(|(name, text)| (*name, text.as_bytes()))
        .collect();
    let whole = epub(&files);
    let mut engine = open(&dir, &whole).unwrap().engine;
    engine.layout(240, 320, 12.0, 150);
    let mut random = Random(200);
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();

    for i in 0..40 {
        cases.push((
            format!("archive cut {i}"),
            whole[..whole.len() * i / 40].to_vec(),
        ));
        let mut bytes = whole.clone();
        random.damage(&mut bytes);
        cases.push((format!("archive damaged {i}"), bytes));
    }
    // Damaged inside a well-formed archive, so that the damage reaches the parsers.
    for (index, (name, content)) in files.iter().enumerate() {
        let cuts = (0..30).map(|i| {
            (
                format!("{name} cut {i}"),
                content[..content.len() * i / 30].to_vec(),
            )
        });
        let damaged = (0..60)
            .map(|i| {
                let mut bytes = content.to_vec();
                random.damage(&mut bytes);
                (format!("{name} damaged {i}"), bytes)
            })
            .collect::<Vec<_>>();
        for (case, bytes) in cuts.chain(damaged) {
            let mut files = files.clone();
            files[index].1 = &bytes;
            cases.push((case, epub(&files)));
        }
    }

    for (case, book) in &cases {
        // Printed only when the test fails, or aborts: the last line names the culprit.
        println!("{case}");
        if let Ok(mut doc) = open_with(&dir, book, &mut engine) {
            exercise(&mut doc);
            std::mem::swap(&mut doc.engine, &mut engine);
        }
    }
}

// The popup lays the note out alone: its language has to come along, to be hyphenated.
#[test]
fn a_note_is_laid_out_in_its_own_language_or_the_books() {
    let chapter = r##"<html xml:lang="fr"><body><p><a href="#a">1</a></p>
<aside epub:type="footnote" id="a"><p>Une note.</p></aside>
<aside epub:type="footnote" id="b" xml:lang="de"><p>Eine Anmerkung.</p></aside>
<aside epub:type="footnote" id="c" lang="it"><p>Una nota.</p></aside></body></html>"##;
    let language = |package: &str, id: &str| {
        let dir = TempDir::new("note-language");
        let files = [
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("c.opf", package.as_bytes()),
            ("a.xhtml", chapter.as_bytes()),
        ];
        let mut doc = open(&dir, &epub(&files)).unwrap();
        let note = doc.note_html(0, &format!("#{id}")).unwrap();
        HtmlDocument::new_from_memory(&note.html).language()
    };
    let english = PACKAGE.replace(
        "<package>",
        "<package><metadata><dc:language>en</dc:language></metadata>",
    );
    assert_eq!(language(PACKAGE, "a").as_deref(), Some("fr"));
    assert_eq!(language(&english, "a").as_deref(), Some("en"));
    assert_eq!(language(&english, "b").as_deref(), Some("de"));
    assert_eq!(language(&english, "c").as_deref(), Some("it"));
    let quoted = english.replace(">en<", ">&quot;&gt;&lt;x<");
    assert_eq!(language(&quoted, "a").as_deref(), Some("&quot;&gt;&lt;x"));
}
