//! Where the book is after its layout changes: the panel, a rotation, sleep.

use plato_core::battery::FakeBattery;
use plato_core::context::Context;
use plato_core::font::Fonts;
use plato_core::framebuffer::Pixmap;
use plato_core::frontlight::LightLevels;
use plato_core::geom::{CycleDir, Point};
use plato_core::gesture::GestureEvent;
use plato_core::library::Library;
use plato_core::settings::Settings;
use plato_core::view::reader::layout_setting::Stepper;
use plato_core::view::reader::Reader;
use plato_core::view::{Bus, Event, Hub, RenderQueue, View, ViewId};
use plato_core::wifi::{Radio, WifiManager, WifiMode};
use std::{
    fs,
    io::Write,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    sync::{mpsc, OnceLock},
    time::{Duration, Instant},
};
use zip::write::SimpleFileOptions;

/// Closing the panel writes `Settings.toml` in the working directory: not the one of the
/// repository, which holds the settings of the emulator.
fn enter_a_working_directory_of_its_own() {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let dir = std::env::temp_dir().join(format!("plato-relayout-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for entry in fs::read_dir(root).unwrap().flatten() {
            if entry.file_type().unwrap().is_dir() {
                symlink(entry.path(), dir.join(entry.file_name())).unwrap();
            }
        }
        std::env::set_current_dir(&dir).unwrap();
        dir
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

struct Book {
    reader: Reader,
    context: Context,
    hub: Hub,
    events: mpsc::Receiver<Event>,
    dir: PathBuf,
}

impl Book {
    fn open(name: &str) -> Book {
        enter_a_working_directory_of_its_own();
        let dir =
            std::env::temp_dir().join(format!("plato-relayout-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        write_epub(&dir.join("book.epub"));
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
        let (hub, events) = mpsc::channel();
        let info = context.library.list(&dir, None, false).0.remove(0);
        let reader = Reader::new(context.fb.rect(), info, &hub, &mut context).unwrap();
        let mut book = Book {
            reader,
            context,
            hub,
            events,
            dir,
        };
        book.drain();
        book
    }

    fn send(&mut self, event: Event) {
        self.reader.handle_event(
            &event,
            &self.hub,
            &mut Bus::new(),
            &mut RenderQueue::new(),
            &mut self.context,
        );
        self.drain();
    }

    fn drain(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.reader.handle_event(
                &event,
                &self.hub,
                &mut Bus::new(),
                &mut RenderQueue::new(),
                &mut self.context,
            );
        }
    }

    fn page(&self) -> usize {
        self.reader.location().1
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
