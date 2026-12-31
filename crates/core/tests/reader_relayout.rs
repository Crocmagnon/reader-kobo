//! Where the book is after its layout changes: the panel, a rotation, sleep.

use plato_core::battery::FakeBattery;
use plato_core::context::Context;
use plato_core::document::epub::EpubDocument;
use plato_core::font::Fonts;
use plato_core::framebuffer::Pixmap;
use plato_core::frontlight::LightLevels;
use plato_core::geom::{CycleDir, Point};
use plato_core::gesture::GestureEvent;
use plato_core::library::Library;
use plato_core::metadata::{ReaderInfo, SimpleStatus};
use plato_core::reader_hub::adapters::epub::to_native;
use plato_core::reader_hub::domain::types::Position;
use plato_core::settings::Settings;
use plato_core::view::reader::layout_setting::Stepper;
use plato_core::view::reader::Reader;
use plato_core::view::{Bus, Event, Hub, RenderQueue, View, ViewId};
use plato_core::wifi::{Radio, WifiManager, WifiMode};
use std::{
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    sync::{mpsc, OnceLock},
    time::{Duration, Instant},
};
use zip::write::SimpleFileOptions;

/// Closing the panel writes `Settings.toml` in the working directory: not the one of the
/// repository, which holds the settings of the emulator.
fn enter_a_working_directory_of_its_own() {
    static DIR: OnceLock<()> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        // Kept from one run to the next.
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reader-relayout");
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "css",
            "fonts",
            "hyphenation-patterns",
            "icons",
            "keyboard-layouts",
        ] {
            if let Err(error) = symlink(root.join(name), dir.join(name)) {
                assert_eq!(error.kind(), ErrorKind::AlreadyExists, "{name}");
            }
        }
        std::env::set_current_dir(dir).unwrap();
    });
}

fn write_epub(path: &Path) {
    let mut archive = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let mut add = |name: &str, text: &str| {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(text.as_bytes()).unwrap();
    };
    add(
        "META-INF/container.xml",
        r#"<container><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#,
    );
    add(
        "book.opf",
        r#"<package><manifest><item id="c" href="c.xhtml"/><item id="s" href="s.css"/></manifest><spine><itemref idref="c"/></spine></package>"#,
    );
    let body: String = (0..600)
        .map(|i| {
            let tail = " and so it goes on".repeat(i % 5);
            format!("<p>Paragraph {i} fills the book{tail}.</p>")
        })
        .collect();
    let head = r#"<head><link rel="stylesheet" href="s.css"/></head>"#;
    add(
        "c.xhtml",
        &format!("<html>{head}<body>{body}</body></html>"),
    );
    add("s.css", "p { font-size: 1.3em }");
    archive.finish().unwrap();
}

/// One file: a picture filling the first page, then the text.
fn write_picture_first_epub(path: &Path) {
    let mut picture = Vec::new();
    let mut encoder = png::Encoder::new(&mut picture, 1000, 1400);
    encoder.set_color(png::ColorType::Grayscale);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&vec![128; 1000 * 1400]).unwrap();
    writer.finish().unwrap();

    let body: String = (0..100)
        .map(|i| format!("<p>Paragraph {i} fills the book.</p>"))
        .collect();
    let mut archive = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let mut add = |name: &str, data: &[u8]| {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(data).unwrap();
    };
    add(
        "META-INF/container.xml",
        br#"<container><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#,
    );
    add(
        "book.opf",
        br#"<package><manifest><item id="c" href="c.xhtml"/><item id="p" href="p.png"/></manifest><spine><itemref idref="c"/></spine></package>"#,
    );
    add("p.png", &picture);
    add(
        "c.xhtml",
        format!(r#"<html><body><img src="p.png"/>{body}</body></html>"#).as_bytes(),
    );
    archive.finish().unwrap();
}

struct Book {
    reader: Reader,
    context: Context,
    hub: Hub,
    events: mpsc::Receiver<Event>,
    dir: PathBuf,
    search_finished: bool,
}

impl Book {
    fn open(name: &str) -> Book {
        Book::open_written(name, write_epub)
    }

    fn open_written(name: &str, write: fn(&Path)) -> Book {
        enter_a_working_directory_of_its_own();
        let dir =
            std::env::temp_dir().join(format!("plato-relayout-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        write(&dir.join("book.epub"));
        let mut library = Library::new(&dir).unwrap();
        library.import(&Settings::default().import);
        let mut context = Context::new(
            Box::new(Pixmap::new(1072, 1448, 1)),
            None,
            library,
            Settings::default(),
            Fonts::load().unwrap(),
            Box::new(FakeBattery::new()),
            Box::new(LightLevels::default()),
            WifiManager::new(
                WifiMode::Off,
                Duration::from_secs(60),
                Radio::Off,
                Instant::now(),
            )
            .0,
        );
        context.load_keyboard_layouts();
        let (hub, events) = mpsc::channel();
        let info = context.library.list(&dir, None, false).0.remove(0);
        let reader = Reader::new(context.fb.rect(), info, &hub, &mut context).unwrap();
        let mut book = Book {
            reader,
            context,
            hub,
            events,
            dir,
            search_finished: false,
        };
        book.drain();
        book
    }

    fn send(&mut self, event: Event) {
        self.handle(event);
        self.drain();
    }

    fn drain(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.handle(event);
        }
    }

    fn handle(&mut self, event: Event) {
        self.search_finished |= matches!(event, Event::SearchFinished(..));
        self.reader.handle_event(
            &event,
            &self.hub,
            &mut Bus::new(),
            &mut RenderQueue::new(),
            &mut self.context,
        );
    }

    fn page(&self) -> usize {
        self.reader.location().1
    }

    fn turn_to_the_end(&mut self) {
        loop {
            let page = self.page();
            self.send(Event::Page(CycleDir::Next));
            if self.page() == page {
                break;
            }
        }
    }

    fn reopen(&mut self) {
        let info = self
            .context
            .library
            .list(&self.dir, None, false)
            .0
            .remove(0);
        self.reader =
            Reader::new(self.context.fb.rect(), info, &self.hub, &mut self.context).unwrap();
        self.drain();
    }

    fn is_finished(&mut self) -> bool {
        self.send(Event::SaveReading);
        let info = self
            .context
            .library
            .list(&self.dir, None, false)
            .0
            .remove(0);
        info.reader.unwrap().finished
    }

    fn saved_page(&mut self) -> usize {
        self.send(Event::SaveReading);
        let info = self
            .context
            .library
            .list(&self.dir, None, false)
            .0
            .remove(0);
        info.reader.unwrap().current_page
    }

    fn open_panel(&mut self) {
        self.send(Event::Show(ViewId::LayoutPanel));
    }

    fn close_panel(&mut self) {
        self.send(Event::Close(ViewId::LayoutPanel));
    }

    /// Opens the panel, taps "+" or "−" on the size, closes the panel.
    fn change_size(&mut self, up: bool) {
        self.open_panel();
        let size = self.context.settings.reader.font_size;
        self.send(Event::StepLayout(Stepper::FontSize, up));
        assert_ne!(self.context.settings.reader.font_size, size);
        self.close_panel();
    }

    fn assert_a_larger_then_smaller_size_comes_back(&mut self) {
        let start = self.page();
        self.change_size(true);
        self.change_size(false);
        assert_eq!(self.page(), start);
    }

    /// Changes the size and checks that the page then shown holds the start of the one shown
    /// before: the place held by an earlier change is forgotten.
    fn assert_a_size_change_follows_the_page_shown(&mut self, up: bool) {
        let shown = self.page();
        self.change_size(up);
        assert_eq!(self.page(), self.reader.place(shown).page);
    }

    /// The page shown after a "+", which holds the place of page eight.
    fn on_a_held_page(name: &str) -> (Book, usize) {
        let mut book = Book::open(name);
        book.turn_pages(8);
        let start = book.page();
        book.change_size(true);
        let shown = book.page();
        assert_ne!(shown, start);
        (book, shown)
    }

    fn search(&mut self, text: &str) {
        self.search_finished = false;
        self.send(Event::Show(ViewId::SearchBar));
        self.send(Event::Submit(ViewId::ReaderSearchInput, text.to_string()));
        while !self.search_finished {
            let event = self
                .events
                .recv_timeout(Duration::from_secs(10))
                .expect("search unfinished");
            self.send(event);
        }
    }

    fn turn_pages(&mut self, count: usize) {
        for _ in 0..count {
            self.send(Event::Page(CycleDir::Next));
        }
    }

    fn rotate_and_back(&mut self) {
        let portrait = *self.reader.rect();
        let landscape = plato_core::rect![0, 0, portrait.height() as i32, portrait.width() as i32];
        for rect in [landscape, portrait] {
            self.reader
                .resize(rect, &self.hub, &mut RenderQueue::new(), &mut self.context);
            self.drain();
        }
    }
}

impl Drop for Book {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
    }
}

#[test]
fn reopening_the_panel_for_each_size_change_does_not_move_the_book_back() {
    let mut book = Book::open("reopen");
    book.turn_pages(8);
    let start = book.page();
    let mut pages = Vec::new();
    for _ in 0..5 {
        book.change_size(true);
        book.change_size(false);
        pages.push(book.page());
    }
    assert_eq!(pages, [start; 5]);
    assert_eq!(book.saved_page(), start);
}

#[test]
fn a_page_moved_to_is_the_one_the_next_changes_come_back_to() {
    let mut book = Book::open("moves");
    book.turn_pages(8);
    book.assert_a_larger_then_smaller_size_comes_back();

    // A page turned with the panel closed.
    let held = book.page();
    book.turn_pages(3);
    assert_ne!(book.page(), held);
    book.assert_a_larger_then_smaller_size_comes_back();

    // Then with it open.
    book.open_panel();
    book.send(Event::StepLayout(Stepper::FontSize, true));
    book.turn_pages(1);
    let turned = book.page();
    book.send(Event::StepLayout(Stepper::FontSize, false));
    book.send(Event::StepLayout(Stepper::FontSize, true));
    assert_eq!(book.page(), turned);
    book.send(Event::StepLayout(Stepper::FontSize, false));
    book.close_panel();
    book.assert_a_larger_then_smaller_size_comes_back();

    // A typed page, the way the contents and the search results jump too.
    let held = book.page();
    book.send(Event::Submit(ViewId::GoToPageInput, "12".to_string()));
    assert_ne!(book.page(), held);
    book.assert_a_larger_then_smaller_size_comes_back();

    // Back to the previous position, by the top left corner.
    let jumped = book.page();
    book.send(Event::Gesture(GestureEvent::Tap(Point::new(10, 10))));
    assert_ne!(book.page(), jumped);
    book.assert_a_larger_then_smaller_size_comes_back();
}

#[test]
fn the_place_is_kept_across_a_rotation_sleep_and_the_book_style() {
    let mut book = Book::open("kept");
    book.turn_pages(8);
    let start = book.page();

    book.change_size(true);
    book.rotate_and_back();
    book.change_size(false);
    assert_eq!(book.page(), start);

    book.open_panel();
    book.send(Event::StepLayout(Stepper::FontSize, true));
    // Going to sleep closes the panel.
    book.send(Event::Suspend);
    book.send(Event::WakeUp);
    book.change_size(false);
    assert_eq!(book.page(), start);

    for _ in 0..4 {
        let style = book.context.settings.reader.ignore_document_css;
        // Where the page holding a far offset starts: what the layout decides.
        let boundary = book.reader.place(30_000).page;
        book.open_panel();
        book.send(Event::ToggleBookStyle);
        book.close_panel();
        assert_ne!(book.context.settings.reader.ignore_document_css, style);
        assert_ne!(book.reader.place(30_000).page, boundary);
    }
    assert_eq!(book.page(), start);
    assert_eq!(book.saved_page(), start);
}

#[test]
fn a_jump_to_the_page_shown_forgets_the_held_place() {
    let (mut book, shown) = Book::on_a_held_page("jump");
    book.send(Event::GoTo(shown + 1));
    assert_eq!(book.page(), shown);
    book.assert_a_size_change_follows_the_page_shown(false);
}

#[test]
fn a_position_received_on_the_page_shown_forgets_the_held_place() {
    let (mut book, shown) = Book::on_a_held_page("received");
    book.reader.keep_received(shown + 1, &mut book.context);
    book.assert_a_size_change_follows_the_page_shown(false);
    let saved = book.saved_page();
    assert_eq!(book.reader.place(saved).page, book.page());
}

#[test]
fn a_search_result_on_the_page_shown_forgets_the_held_place() {
    let (mut book, shown) = Book::on_a_held_page("result");
    // In every paragraph: a result for each page.
    book.search("fills");
    // Away, then on through the results until the page is shown again.
    book.send(Event::Submit(ViewId::GoToResultsPageInput, "1".to_string()));
    assert_ne!(book.page(), shown);
    let mut index = 1;
    while book.page() != shown {
        index += 1;
        assert!(index < 600, "no result on the page");
        book.send(Event::Submit(
            ViewId::GoToResultsPageInput,
            index.to_string(),
        ));
    }
    book.assert_a_size_change_follows_the_page_shown(false);
}

#[test]
fn a_neighbouring_search_result_forgets_the_held_place() {
    let (mut book, shown) = Book::on_a_held_page("neighbor");
    book.search("fills");
    book.send(Event::ResultsPage(CycleDir::Next));
    book.send(Event::ResultsPage(CycleDir::Previous));
    assert_eq!(book.page(), shown);
    book.assert_a_size_change_follows_the_page_shown(false);
}

#[test]
fn a_page_turned_and_turned_back_forgets_the_held_place() {
    let (mut book, shown) = Book::on_a_held_page("back");
    book.send(Event::Page(CycleDir::Next));
    book.send(Event::Page(CycleDir::Previous));
    assert_eq!(book.page(), shown);
    book.assert_a_size_change_follows_the_page_shown(false);
}

#[test]
fn a_finished_book_reopens_on_its_last_page_and_stays_finished() {
    let mut book = Book::open("finished");
    book.turn_to_the_end();
    let last = book.page();
    assert!(book.is_finished());

    book.reopen();
    assert_eq!(book.page(), last);
    assert!(book.is_finished());
    // Left open at a reboot, it comes back.
    let resumed = book.context.library.resume_book(Path::new("book.epub"));
    assert!(resumed.is_some());

    book.send(Event::Page(CycleDir::Previous));
    let back = book.page();
    assert!(back < last);
    assert!(book.is_finished());
    book.reopen();
    assert_eq!(book.page(), back);
    assert!(book.is_finished());
}

#[test]
fn a_book_finished_without_a_position_opens_on_its_last_page() {
    let mut book = Book::open("finished-elsewhere");
    let first = book.page();
    book.turn_to_the_end();
    let last = book.page();
    let path = Path::new("book.epub");
    book.context.library.set_status(path, SimpleStatus::New);
    book.context
        .library
        .set_status(path, SimpleStatus::Finished);

    book.reopen();
    assert_ne!(last, first);
    assert_eq!(book.page(), last);
    assert!(book.is_finished());
}

#[test]
fn a_finished_book_left_within_its_first_page_opens_there() {
    let mut book = Book::open("finished-first-page");
    let first = book.page();
    book.send(Event::Page(CycleDir::Next));
    let within = (first + book.page()) / 2;
    book.context.library.sync_reader_info(
        "book.epub",
        &ReaderInfo {
            current_page: within,
            finished: true,
            ..Default::default()
        },
    );

    book.reopen();
    assert_eq!(book.page(), first);
    assert_eq!(book.saved_page(), within);
}

#[test]
fn a_finished_book_at_the_first_word_of_its_text_opens_on_its_last_page() {
    let mut book = Book::open_written("finished-picture", write_picture_first_epub);
    let first = book.page();
    book.turn_to_the_end();
    let last = book.page();
    // Where a position received as "the start" lands.
    let mut doc = EpubDocument::new(book.dir.join("book.epub")).unwrap();
    let start = Position {
        format: 1,
        file: "v1".into(),
        spine: 0,
        fraction: 0.0,
        approximate: true,
    };
    let word = to_native(&mut doc, &start).unwrap();
    assert!(word > first);
    book.context.library.sync_reader_info(
        "book.epub",
        &ReaderInfo {
            current_page: word,
            finished: true,
            ..Default::default()
        },
    );

    book.reopen();
    assert_eq!(book.page(), last);
}
