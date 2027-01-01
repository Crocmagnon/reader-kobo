//! Sliding a finger over words, adjusting a selection and typing a page to go to.
#![allow(clippy::unwrap_used)] // `allow-unwrap-in-tests` does not reach the helpers.

use plato_core::battery::FakeBattery;
use plato_core::context::Context;
use plato_core::document::BYTES_PER_PAGE;
use plato_core::font::Fonts;
use plato_core::framebuffer::{Pixmap, UpdateMode};
use plato_core::frontlight::LightLevels;
use plato_core::geom::{CycleDir, Dir, Point, Rectangle};
use plato_core::gesture::GestureEvent;
use plato_core::input::{DeviceEvent, FingerStatus};
use plato_core::library::Library;
use plato_core::metadata::{Annotation, SimpleStatus};
use plato_core::settings::Settings;
use plato_core::view::common::locate_by_id;
use plato_core::view::reader::Reader;
use plato_core::view::{
    handle_event, Bus, EntryId, Event, Hub, KeyboardEvent, RenderQueue, View, ViewId,
};
use plato_core::wifi::{Radio, WifiManager, WifiMode};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use zip::write::SimpleFileOptions;

/// The first four paragraphs of the book, each one line on screen.
const WORDS: [&str; 16] = [
    "amber", "birch", "cedar", "dune", "ember", "fjord", "grove", "heath", "iris", "juniper",
    "kelp", "larch", "maple", "nettle", "oak", "pine",
];

struct Book {
    reader: Reader,
    context: Context,
    hub: Hub,
    dir: PathBuf,
    events: mpsc::Receiver<Event>,
}

fn write_epub(path: &std::path::Path, head: &str, filler: usize) {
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
        r#"<package><manifest><item id="c" href="c.xhtml"/></manifest><spine><itemref idref="c"/></spine></package>"#,
    );
    let mut body = head.to_string();
    for line in WORDS.chunks(4) {
        body.push_str(&format!("<p>{}</p>", line.join(" ")));
    }
    for i in 0..filler {
        body.push_str(&format!(
            "<p>Filler paragraph {i} keeps the book long enough to jump around in it.</p>"
        ));
    }
    add("c.xhtml", &format!("<html><body>{body}</body></html>"));
    archive.finish().unwrap();
}

impl Book {
    fn open(name: &str) -> Book {
        Book::open_sized(name, 600)
    }

    /// With `filler` paragraphs after the first four.
    fn open_sized(name: &str, filler: usize) -> Book {
        Book::open_headed(name, "", filler)
    }

    /// With `head` before the text.
    fn open_headed(name: &str, head: &str, filler: usize) -> Book {
        std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
        let dir =
            std::env::temp_dir().join(format!("plato-gestures-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        write_epub(&dir.join("book.epub"), head, filler);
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
            dir,
            events,
        };
        // The page is laid out once the reader reads what it sent itself.
        book.drain();
        book
    }

    fn drain(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.send(event);
        }
    }

    /// Removes a menu, as the application does once one of its entries is chosen.
    fn close_menu(&mut self, id: ViewId) {
        let index = locate_by_id(&self.reader, id).expect("the menu is open");
        self.reader.children_mut().remove(index);
    }

    /// Types `note` in the open note input and submits it.
    fn type_note(&mut self, note: &str) {
        self.drain();
        for c in note.chars() {
            self.send(Event::Keyboard(KeyboardEvent::Append(c)));
        }
        self.send(Event::Keyboard(KeyboardEvent::Submit));
        self.drain();
    }

    fn annotations(&mut self) -> Vec<Annotation> {
        self.send(Event::SaveReading);
        let info = self
            .context
            .library
            .list(&self.dir, None, false)
            .0
            .remove(0);
        info.reader.unwrap().annotations
    }

    fn send(&mut self, event: Event) -> RenderQueue {
        let mut rq = RenderQueue::new();
        let mut bus = Bus::new();
        handle_event(
            &mut self.reader,
            &event,
            &self.hub,
            &mut bus,
            &mut rq,
            &mut self.context,
        );
        for event in bus {
            self.hub.send(event).unwrap();
        }
        rq
    }

    /// The zones redrawn the way a selection is, sorted.
    fn redrawn(&mut self, event: Event) -> Vec<Rectangle> {
        let rq = self.send(event);
        sorted(
            rq.iter()
                .filter(|((mode, _), _)| *mode == UpdateMode::Fast)
                .flat_map(|(_, zones)| zones.iter().map(|(_, rect)| *rect))
                .collect(),
        )
    }

    fn hold(&mut self, point: Point) -> Vec<Rectangle> {
        self.redrawn(Event::Gesture(GestureEvent::HoldFingerShort(point, 1)))
    }

    /// Where the words of the first four lines are: what holding a finger on each one redraws.
    fn words(&mut self) -> Vec<Rectangle> {
        let mut seen = HashSet::new();
        let mut words = Vec::new();
        for y in (0..700).step_by(12) {
            for x in (0..1072).step_by(24) {
                let point = Point::new(x, y);
                for rect in self.hold(point) {
                    if seen.insert((rect.min.x, rect.min.y)) {
                        words.push(rect);
                    }
                }
                // Drops the selection.
                self.send(Event::Gesture(GestureEvent::HoldFingerLong(point, 1)));
            }
        }
        words.sort_by_key(|r| (r.min.y, r.min.x));
        words.truncate(WORDS.len());
        assert_eq!(words.len(), WORDS.len());
        for line in words.chunks(4) {
            assert!(line.iter().all(|r| r.min.y == line[0].min.y), "{line:?}");
        }
        words
    }

    fn slide_to(&mut self, word: Rectangle) -> Vec<Rectangle> {
        self.redrawn(Event::Device(DeviceEvent::Finger {
            id: 1,
            time: 0.0,
            status: FingerStatus::Motion,
            position: word.center(),
        }))
    }

    fn tap(&mut self, word: Rectangle) -> Vec<Rectangle> {
        self.redrawn(Event::Gesture(GestureEvent::Tap(word.center())))
    }

    /// Highlights the selection and reads it back from what is saved.
    fn highlight(&mut self) -> Annotation {
        self.send(Event::Select(EntryId::HighlightSelection));
        self.annotations().pop().unwrap()
    }

    fn page(&self) -> usize {
        self.reader.location().1
    }

    /// The start of the page holding `offset`.
    fn page_holding(&self, offset: usize) -> usize {
        self.reader.place(offset).page
    }

    fn type_page(&mut self, text: &str) {
        self.send(Event::Submit(ViewId::GoToPageInput, text.to_string()));
    }
}

impl Drop for Book {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
    }
}

fn sorted(mut zones: Vec<Rectangle>) -> Vec<Rectangle> {
    zones.sort_by_key(|r| (r.min.y, r.min.x, r.max.y, r.max.x));
    zones
}

/// From the left of `first` to the right of `last`, on their line.
fn span(first: Rectangle, last: Rectangle) -> Rectangle {
    let mut zone = first;
    zone.absorb(&last);
    zone
}

/// What follows `word` up to the end of `last`.
fn after(word: Rectangle, next: Rectangle, last: Rectangle) -> Rectangle {
    let mut zone = span(next, last);
    zone.min.x = word.max.x;
    zone.min.y = zone.min.y.min(word.min.y);
    zone.max.y = zone.max.y.max(word.max.y);
    zone
}

/// From `first` up to where `word` starts.
fn before(first: Rectangle, previous: Rectangle, word: Rectangle) -> Rectangle {
    let mut zone = span(first, previous);
    zone.max.x = word.min.x;
    zone.min.y = zone.min.y.min(word.min.y);
    zone.max.y = zone.max.y.max(word.max.y);
    zone
}

#[test]
fn sliding_a_finger_forward_then_back_redraws_what_changes() {
    let mut book = Book::open("slide");
    let w = book.words();
    assert_eq!(book.hold(w[5].center()), [w[5]]);

    // Forward, on the line, then two lines down.
    assert_eq!(book.slide_to(w[7]), [after(w[5], w[6], w[7])]);
    assert_eq!(book.slide_to(w[7]), []);
    assert_eq!(
        book.slide_to(w[14]),
        [w[7], span(w[8], w[11]), span(w[12], w[14])]
    );

    // Back past the word first held, which stays selected.
    assert_eq!(
        book.slide_to(w[1]),
        [
            span(w[1], w[3]),
            before(w[4], w[4], w[5]),
            after(w[5], w[6], w[7]),
            span(w[8], w[11]),
            span(w[12], w[14]),
        ]
    );

    book.send(Event::Device(DeviceEvent::Finger {
        id: 1,
        time: 0.0,
        status: FingerStatus::Up,
        position: w[1].center(),
    }));
    assert_eq!(book.highlight().text, WORDS[1..=5].join(" "));
}

#[test]
fn a_tap_adjusts_either_end_of_a_selection() {
    let mut book = Book::open("adjust");
    let w = book.words();
    book.hold(w[5].center());
    book.send(Event::Select(EntryId::AdjustSelection));

    // Past the end, then before the start.
    assert_eq!(
        book.tap(w[14]),
        [
            after(w[5], w[6], w[7]),
            span(w[8], w[11]),
            span(w[12], w[14])
        ]
    );
    assert_eq!(book.tap(w[1]), [span(w[1], w[3]), before(w[4], w[4], w[5])]);
    assert_eq!(book.tap(w[1]), []);
    // Inside, the nearer end moves.
    assert_eq!(book.tap(w[2]), [before(w[1], w[1], w[2])]);
    assert_eq!(book.tap(w[13]), [after(w[13], w[14], w[14])]);

    assert_eq!(book.highlight().text, WORDS[2..=13].join(" "));
}

#[test]
fn a_book_marked_new_reopens_at_the_start_with_its_highlights() {
    let mut book = Book::open("marked-new");
    let w = book.words();
    book.hold(w[1].center());
    book.send(Event::Device(DeviceEvent::Finger {
        id: 1,
        time: 0.0,
        status: FingerStatus::Up,
        position: w[1].center(),
    }));
    book.highlight();
    let start = book.page();
    book.type_page("5");
    assert_ne!(book.page(), start);
    book.send(Event::SaveReading);

    let path = PathBuf::from("book.epub");
    book.context.library.set_status(&path, SimpleStatus::New);
    let info = book.context.library.book(&path).unwrap();
    assert_eq!(info.simple_status(), SimpleStatus::New);
    book.reader = Reader::new(book.context.fb.rect(), info, &book.hub, &mut book.context).unwrap();
    assert_eq!(book.page(), start);
    book.send(Event::SaveReading);

    let info = book.context.library.book(&path).unwrap();
    assert_eq!(info.simple_status(), SimpleStatus::New);
    assert_eq!(info.reader.unwrap().annotations.len(), 1);
}

#[test]
fn a_book_is_new_until_read_past_its_start() {
    let mut book = Book::open("past-start");
    let path = PathBuf::from("book.epub");
    let saved = |book: &mut Book| {
        book.send(Event::SaveReading);
        book.context
            .library
            .book(&PathBuf::from("book.epub"))
            .unwrap()
    };
    let start = book.page();

    // Opened, then written on its first page: what was written and the opening stay.
    let w = book.words();
    book.hold(w[1].center());
    book.send(Event::Device(DeviceEvent::Finger {
        id: 1,
        time: 0.0,
        status: FingerStatus::Up,
        position: w[1].center(),
    }));
    book.highlight();
    let info = saved(&mut book);
    assert_eq!(info.simple_status(), SimpleStatus::New);
    assert_eq!(info.reader.as_ref().unwrap().annotations.len(), 1);
    assert!(info.reading().is_some());
    assert!(book.context.library.resume_book(&path).is_some());

    book.send(Event::Page(CycleDir::Next));
    assert_eq!(saved(&mut book).simple_status(), SimpleStatus::Reading);

    book.send(Event::Page(CycleDir::Previous));
    assert_eq!(book.page(), start);
    assert_eq!(saved(&mut book).simple_status(), SimpleStatus::Reading);
}

#[test]
fn text_counted_but_not_drawn_before_the_first_page_does_not_hide_the_start() {
    for (name, head) in [
        ("blank-head", "<p>&#160;</p>"),
        ("hidden-head", r#"<p style="display:none">Hidden title</p>"#),
    ] {
        let mut book = Book::open_headed(name, head, 600);
        let path = PathBuf::from("book.epub");
        book.send(Event::SaveReading);
        let info = book.context.library.book(&path).unwrap();
        assert_eq!(info.simple_status(), SimpleStatus::New, "{name}");

        book.send(Event::Page(CycleDir::Next));
        book.send(Event::SaveReading);
        let info = book.context.library.book(&path).unwrap();
        assert_eq!(info.simple_status(), SimpleStatus::Reading, "{name}");
    }
}

#[test]
fn a_book_of_one_page_is_finished_by_turning_it() {
    let mut book = Book::open_sized("one-page", 0);
    book.send(Event::SaveReading);
    let path = PathBuf::from("book.epub");
    let info = book.context.library.book(&path).unwrap();
    assert_eq!(info.simple_status(), SimpleStatus::New);

    book.send(Event::Page(CycleDir::Next));
    book.send(Event::SaveReading);
    let info = book.context.library.book(&path).unwrap();
    assert_eq!(info.simple_status(), SimpleStatus::Finished);
}

#[test]
fn a_typed_page_is_read_in_every_form() {
    let mut book = Book::open("typed-page");
    let count = book.reader.location().2;

    // A typed number counts synthetic pages, not bytes.
    let bytes = BYTES_PER_PAGE as usize;
    let check = |book: &mut Book, text: &str, offset: usize| {
        let expected = book.page_holding(offset);
        assert_ne!(expected, book.page(), "{text:?} would prove nothing");
        book.type_page(text);
        assert_eq!(book.page(), expected, "after {text:?}");
    };
    check(&mut book, "12", 12 * bytes);
    let named = book.page();
    book.send(Event::Submit(ViewId::NamePageInput, "5".to_string()));
    let offset = book.page() + 2 * bytes;
    check(&mut book, "+2", offset);
    let offset = book.page() - 2 * bytes;
    check(&mut book, "-2", offset);
    check(&mut book, "50%", count / 2);
    check(&mut book, "(", 0);
    check(&mut book, ")", count - 1);
    check(&mut book, "'5", named);
}

#[test]
fn a_note_edited_while_adjusting_a_selection_goes_to_the_chosen_highlight() {
    let mut book = Book::open("note-while-adjusting");
    book.context.load_keyboard_layouts();
    let w = book.words();
    let first = book.page();
    let point = Point::new(300, 500);
    book.type_page("5");
    book.hold(point);
    let highlight = book.highlight();
    book.type_page("(");
    assert_eq!(book.page(), first);

    book.hold(w[5].center());
    book.send(Event::Select(EntryId::AdjustSelection));
    book.type_page("5");
    book.hold(point);
    book.send(Event::Select(EntryId::EditAnnotationNote(
        highlight.selection,
    )));
    book.close_menu(ViewId::AnnotationMenu);
    book.type_note("mine");

    let notes: Vec<_> = book
        .annotations()
        .into_iter()
        .map(|a| (a.selection, a.note))
        .collect();
    assert_eq!(notes, [(highlight.selection, "mine".to_string())]);
    // The selection is gone: a tap turns the page again.
    let page = book.page();
    book.send(Event::Gesture(GestureEvent::Tap(Point::new(1000, 700))));
    book.drain();
    assert_ne!(book.page(), page);
}

#[test]
fn an_arrow_to_the_last_results_page_without_any_result_does_nothing() {
    let mut book = Book::open("arrow-without-results");
    book.context.load_keyboard_layouts();
    let page = book.page();
    book.send(Event::Show(ViewId::SearchBar));
    book.drain();
    book.send(Event::Submit(
        ViewId::ReaderSearchInput,
        "zzzzqqq".to_string(),
    ));
    book.send(Event::Gesture(GestureEvent::Arrow {
        dir: Dir::East,
        start: Point::new(100, 500),
        end: Point::new(900, 500),
    }));
    assert_eq!(book.page(), page);
}
