use std::io::Write;
use zip::write::SimpleFileOptions;
use crate::reader_hub::test_support::TempDir;
use super::*;

const CONTAINER: &str = r#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#;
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
    epub(&[("META-INF/container.xml", CONTAINER.as_bytes()),
           ("c.opf", PACKAGE.as_bytes()),
           ("a.xhtml", chapter.as_bytes())])
}

fn open(dir: &TempDir, book: &[u8]) -> Result<EpubDocument, Error> {
    let path = dir.join("book.epub");
    fs::write(&path, book)?;
    let mut doc = EpubDocument::new(&path)?;
    doc.engine.load_test_fonts();
    Ok(doc)
}

/// Lays out, draws and reads the first pages, and returns their words.
fn read(doc: &mut EpubDocument, max_pages: usize) -> String {
    let mut words = String::new();
    let Some(mut offset) = doc.resolve_location(Location::Exact(0)) else { return words };
    for _ in 0..max_pages {
        doc.pixmap(Location::Exact(offset), 1.0, 1);
        for word in doc.words(Location::Exact(offset)).map(|(words, _)| words).unwrap_or_default() {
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
    std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(|| {
        for (open_tag, close_tag) in [("<div>", "</div>"), ("<span>", "</span>"), ("<ul><li>", "</li></ul>"),
                                      (r##"<a href="#x">"##, "</a>")] {
            let chapter = format!("<html><body>{}<p>bottom</p>{}<p>after</p></body></html>",
                                  open_tag.repeat(10_000), close_tag.repeat(10_000));
            let dir = TempDir::new("deep");
            let words = read(&mut open(&dir, &book(&chapter)).unwrap(), 3);
            assert!(words.contains("bottom") && words.contains("after"), "{open_tag}: {words}");
        }
    }).unwrap().join().unwrap();
}

#[test]
fn a_broken_svg_image_is_left_out() {
    let chapter = r#"<html><body><p>before <img src="i.svg"/> after</p></body></html>"#;
    for svg in ["", "<svg", "<html/>"] {
        let book = epub(&[("META-INF/container.xml", CONTAINER.as_bytes()),
                          ("c.opf", PACKAGE.as_bytes()),
                          ("a.xhtml", chapter.as_bytes()),
                          ("i.svg", svg.as_bytes())]);
        let dir = TempDir::new("svg");
        let words = read(&mut open(&dir, &book).unwrap(), 2);
        assert!(words.contains("before") && words.contains("after"), "{svg:?}: {words}");
    }
}
