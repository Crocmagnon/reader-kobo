pub mod search_results;
use self::search_results::{Hit, SearchResults};
use self::sync_line::SyncLine;
use crate::clock;
use crate::helpers::MutexExt;
mod bottom_bar;
mod chapter_counter;
mod chapter_label;
mod chapters;
mod footnote_popup;
mod layout;
mod layout_panel;
pub mod layout_setting;
mod menus;
mod pagination;
mod results_bar;
mod results_label;
mod scrubber;
mod search;
mod selection;
mod sync_line;
mod taps;
mod toc_view;

use self::bottom_bar::BottomBar;
use self::layout_setting::{toggled_book_style, LayoutSetting};
use self::results_bar::ResultsBar;
use self::scrubber::Scrubber;
use super::loading;
use super::top_bar::TopBar;
use crate::color::{BLACK, GRAY03, GRAY10, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::html::HtmlDocument;
use crate::document::{annotations_as_html, bookmarks_as_html, TocEntry};
use crate::document::{
    file_kind, kept_position, open, relayout_position, scaled_page, BoundedText, Document,
    Location, RelayoutAnchor, TextLocation, BYTES_PER_PAGE,
};
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, Pixmap, UpdateMode};
use crate::geom::{BorderSpec, Boundary, CornerSpec, Point, Rectangle};
use crate::geom::{CycleDir, DiagDir, Dir, LinearDir};
use crate::gesture::GestureEvent;
use crate::helpers::{first_n_words, trim_non_alphanumeric};
use crate::input::{ButtonCode, ButtonStatus, DeviceEvent, FingerStatus};
use crate::metadata::make_query;
use crate::metadata::{Annotation, FileInfo, Info, ReaderInfo};
use crate::metadata::{DEFAULT_CONTRAST_EXPONENT, DEFAULT_CONTRAST_GRAY};
use crate::picture::Picture;
use crate::reader_hub;
use crate::reader_hub::domain::types::Choice;
use crate::settings::{BottomRightGestureAction, FinishedAction, ProgressBarSettings};
use crate::settings::{
    DEFAULT_FONT_FAMILY, DEFAULT_LINE_HEIGHT, DEFAULT_MARGIN_WIDTH, DEFAULT_TEXT_ALIGN,
};
use crate::settings::{HYPHEN_PENALTY, STRETCH_TOLERANCE};
use crate::unit::scale_by_dpi;
use crate::view::common::{get_save_path, locate, locate_by_id};
use crate::view::common::{
    toggle_battery_menu, toggle_clock_menu, toggle_main_menu, toggle_wifi_menu,
};
use crate::view::filler::Filler;
use crate::view::frontlight::FrontlightWindow;
use crate::view::icon::icon_pixmap;
use crate::view::image_viewer::ImageViewer;
use crate::view::light_gesture::{
    adjust_light, band_width, edge_swipe, has_warmth, only_notifications, stroke_ends,
};
use crate::view::notification::Notification;
use crate::view::search_bar::SearchBar;
use crate::view::{Bus, Event, Hub, RenderData, RenderQueue, View};
use crate::view::{EntryId, Id, SliderId, ViewId, ID_FEEDER};
use rustc_hash::{FxHashMap, FxHashSet};
use septem::Digit;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::mem::drop;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering as AtomicOrdering;
use std::sync::{Arc, Mutex};
use std::thread;

const HISTORY_SIZE: usize = 32;
const RECT_DIST_JITTER: f32 = 24.0;
const ANNOTATION_DRIFT: u8 = 0x44;
const HIGHLIGHT_DRIFT: u8 = 0x22;
const MEM_SCHEME: &str = "mem:";
const MAX_SEARCH_RESULTS: usize = 200;
const PAGES_PER_SAVE: usize = 5;

struct Chapter {
    pub title: String,
    pub page: usize,
    pub progress: f32,
    pub remain: f32,
    toc: Option<Vec<TocEntry>>,
}

impl Default for Chapter {
    fn default() -> Self {
        Chapter {
            title: String::default(),
            page: usize::MAX,
            progress: 0.0,
            remain: 0.0,
            toc: None,
        }
    }
}

/// A position in the open book, as the reader would show it.
pub struct Place {
    /// Start of the page holding it.
    pub page: usize,
    pub label: String,
}

pub struct Reader {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    doc: Arc<Mutex<Box<dyn Document>>>,
    cache: BTreeMap<usize, Resource>,         // Cached page pixmaps.
    chunks: Vec<RenderChunk>,                 // Chunks of pages being rendered.
    text: FxHashMap<usize, Vec<BoundedText>>, // Text of the current chunks.
    annotations: FxHashMap<usize, Vec<Annotation>>, // Annotations for the current chunks.
    noninverted_regions: FxHashMap<usize, Vec<Boundary>>,
    focus: Option<ViewId>,
    search: Option<Search>,
    search_direction: LinearDir,
    held_buttons: FxHashSet<ButtonCode>,
    selection: Option<Selection>,
    target_annotation: Option<[TextLocation; 2]>,
    history: VecDeque<usize>,
    state: State,
    info: Info,
    current_page: usize,
    /// The position found on opening, or received since, which can point within a page. Kept
    /// apart from the last one saved, which reading on writes over.
    exact_position: usize,
    // Kept across rotations and panel changes, see `relayout_position`. Every move in the book
    // drops it, even one that ends on the page already shown.
    relayout_anchor: Option<RelayoutAnchor>,
    pages_count: usize,
    contrast: Contrast,
    synthetic: bool,
    page_turns: usize,
    pages_since_save: usize,
    marks_changed: bool,
    ephemeral: bool,
    finished: bool,
    progress_bar: ProgressBarSettings,
    chapter: RefCell<Chapter>, // cache chapter info
    time_format: String,
    dirty_clock: RefCell<bool>,
    font_size: f32,
    chapter_endpoint_lookahead_files: usize,
    loading_indicator_shown: Cell<bool>,
    chapter_count_layout: Option<chapter_counter::Layout>,
    chapter_counts: BTreeMap<usize, Option<usize>>,
    chapter_count_generation: Id,
    pagination: Option<pagination::Pass>,
    book_turns: pagination::BookTurns,
    chapter_count_page: Option<usize>,
    chapter_count_worker: Option<chapter_counter::Worker>,
    prefetch_generation: Id,
    margin_applied: bool,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
enum State {
    Idle,
    Selection(i32),
    AdjustSelection,
}

#[derive(Debug)]
struct Selection {
    start: TextLocation,
    end: TextLocation,
    anchor: TextLocation,
}

#[derive(Debug)]
struct Resource {
    pixmap: Pixmap,
    frame: Rectangle, // The pixmap's rectangle.
    scale: f32,
}

#[derive(Debug, Clone)]
struct RenderChunk {
    location: usize,
    frame: Rectangle, // A subrectangle of the corresponding resource's frame.
    position: Point,
    scale: f32,
}

#[derive(Debug)]
struct Search {
    generation: Id,
    delivery_ready: Arc<AtomicBool>,
    hits: Vec<Hit>,
    list_page: usize,
    query: String,
    highlights: BTreeMap<usize, Vec<Vec<Boundary>>>,
    running: Arc<AtomicBool>,
    current_page: usize,
    results_count: usize,
}

impl Default for Search {
    fn default() -> Self {
        Search {
            generation: ID_FEEDER.next(),
            delivery_ready: Arc::new(AtomicBool::new(true)),
            hits: Vec::new(),
            list_page: 0,
            query: String::new(),
            highlights: BTreeMap::new(),
            running: Arc::new(AtomicBool::new(true)),
            current_page: 0,
            results_count: 0,
        }
    }
}

#[derive(Debug)]
struct Contrast {
    exponent: f32,
    gray: f32,
}

impl Default for Contrast {
    fn default() -> Contrast {
        Contrast {
            exponent: DEFAULT_CONTRAST_EXPONENT,
            gray: DEFAULT_CONTRAST_GRAY,
        }
    }
}

fn scaling_factor(rect: &Rectangle, dims: (f32, f32)) -> f32 {
    let (page_width, page_height) = dims;
    (rect.width() as f32 / page_width).min(rect.height() as f32 / page_height)
}

impl Reader {
    /// The document's path, current page and page count (read by the emulator's `state` command).
    pub fn location(&self) -> (&std::path::Path, usize, usize) {
        (&self.info.file.path, self.current_page, self.pages_count)
    }

    pub fn place(&self, offset: usize) -> Place {
        let mut doc = self.doc.locked();
        let page = doc
            .resolve_location(Location::Exact(offset))
            .unwrap_or(offset);
        let toc = self.toc().or_else(|| doc.toc());
        let title = toc
            .as_ref()
            .and_then(|toc| doc.chapter(page, toc))
            .map(|(chapter, _, _)| chapter.title.clone())
            .unwrap_or_default();
        let label = reader_hub::ui::position_label(&title, page, self.pages_count, self.synthetic);
        Place { page, label }
    }

    /// Whether nothing covers the book but bars, notifications and the position question.
    pub fn shows_book(&self) -> bool {
        self.children.iter().all(|child| {
            child.is::<TopBar>()
                || child.is::<BottomBar>()
                || child.is::<Scrubber>()
                || child.is::<ResultsBar>()
                || child.is::<SearchBar>()
                || child.is::<SyncLine>()
                || child.is::<Filler>()
                || child.is::<Notification>()
                || child.view_id() == Some(ViewId::PositionDialog)
        })
    }

    /// The number of hits of the current search, if any.
    pub fn search_hits(&self) -> Option<usize> {
        self.search.as_ref().map(|s| s.hits.len())
    }

    /// What the sync line of the bars reads, if there is one.
    pub fn sync_line(&self) -> Option<&str> {
        let index = locate::<SyncLine>(self)?;
        self.children[index]
            .downcast_ref::<SyncLine>()
            .map(SyncLine::text)
    }

    pub fn update_sync_line(&mut self, rq: &mut RenderQueue, context: &Context) {
        if let Some(index) = locate::<SyncLine>(self) {
            let line = self.children[index].expect_mut::<SyncLine>();
            line.update(sync_line::text(context), rq);
        }
    }

    /// Records `offset`, received from another e-reader and on the displayed page, as the
    /// position read, on disk.
    pub fn keep_received(&mut self, offset: usize, context: &mut Context) {
        if let Some(ref mut r) = self.info.reader {
            self.exact_position = offset;
            self.relayout_anchor = None;
            r.current_page = offset;
            context.library.sync_reader_info(&self.info.file.path, r);
        }
        self.save_reading(context);
        context.library.flush();
    }

    /// An HTML page shown over a book (annotations, bookmarks, CSS settings), not a book.
    pub fn is_ephemeral(&self) -> bool {
        self.ephemeral
    }

    pub fn new(
        rect: Rectangle,
        mut info: Info,
        hub: &Hub,
        context: &mut Context,
    ) -> Option<Reader> {
        let id = ID_FEEDER.next();
        let settings_snapshot = context.settings.clone();
        let settings = &settings_snapshot;
        let path = context.library.home.join(&info.file.path);
        let font_size = settings.reader.font_size;

        // `open` also reads images and PDFs, for the sleep screens, icons and thumbnails.
        if !matches!(file_kind(&path).as_deref(), Some("epub" | "html" | "htm")) {
            return None;
        }

        let reader = open(&path).and_then(|mut doc| {
            doc.set_layout_cache_root(&context.library.home);
            let (width, height) = context.display.dims;

            doc.layout(width, height, font_size, CURRENT_DEVICE.dpi);
            doc.set_font_weight(settings.reader.font_weight);

            let synthetic = doc.has_synthetic_page_numbers();

            let mut progress_bar = settings.reader.progress_bar.clone();
            progress_bar.enabled = info
                .reader
                .as_ref()
                .and_then(|r| r.show_progress_bar)
                .unwrap_or(progress_bar.enabled);
            progress_bar.book_turns = info
                .reader
                .as_ref()
                .and_then(|r| r.book_turns)
                .unwrap_or(progress_bar.book_turns);

            let margin_width = settings.reader.margin_width;

            if margin_width != DEFAULT_MARGIN_WIDTH {
                doc.set_margin_width(margin_width, synthetic && progress_bar.enabled);
            }

            let font_family = &settings.reader.font_family;

            if font_family != DEFAULT_FONT_FAMILY {
                doc.set_font_family(font_family, &settings.reader.font_path);
            }

            let line_height = settings.reader.line_height;

            if (line_height - DEFAULT_LINE_HEIGHT).abs() > f32::EPSILON {
                doc.set_line_height(line_height);
            }

            let text_align = settings.reader.text_align;

            if text_align != DEFAULT_TEXT_ALIGN {
                doc.set_text_align(text_align);
            }

            let hyphen_penalty = settings.reader.paragraph_breaker.hyphen_penalty;

            if hyphen_penalty != HYPHEN_PENALTY {
                doc.set_hyphen_penalty(hyphen_penalty);
            }

            let stretch_tolerance = settings.reader.paragraph_breaker.stretch_tolerance;

            if stretch_tolerance != STRETCH_TOLERANCE {
                doc.set_stretch_tolerance(stretch_tolerance);
            }

            if settings.reader.ignore_document_css {
                doc.set_ignore_document_css(true);
            }

            let mut contrast = Contrast::default();
            let pages_count = doc.pages_count();
            if pages_count == 0 {
                return None;
            }
            let mut current_page;
            let mut exact_position;
            let mut finished = false;

            // TODO: use get_or_insert_with?
            if let Some(ref mut r) = info.reader {
                r.opened = clock::local_now();
                // Marked new: nothing read yet.
                r.at_start |= std::mem::take(&mut r.unread);

                // Without synthetic page numbers, a location is a page of the layout it was saved in.
                if !synthetic {
                    r.current_page = scaled_page(r.current_page, r.pages_count, pages_count);
                    r.pages_count = pages_count;
                }

                if super::loading::likely_slow(doc.pending_layout_bytes(
                    Location::Exact(r.current_page),
                    &[],
                    0,
                )) {
                    super::loading::show(context);
                }
                exact_position = r.current_page;
                current_page = doc
                    .resolve_location(Location::Exact(r.current_page))
                    .or_else(|| doc.resolve_location(Location::Exact(0)))?;

                finished = r.finished;
                // At the start, so no position: finished elsewhere, or marked read unopened.
                if finished && doc.is_start(r.current_page) {
                    let end = Location::Exact(pages_count.saturating_sub(1));
                    if super::loading::likely_slow(doc.pending_layout_bytes(end.clone(), &[], 0)) {
                        super::loading::show(context);
                    }
                    if let Some(last) = doc.resolve_location(end) {
                        current_page = last;
                        exact_position = last;
                        r.current_page = last;
                    }
                }

                if let Some(exponent) = r.contrast_exponent {
                    contrast.exponent = exponent;
                }

                if let Some(gray) = r.contrast_gray {
                    contrast.gray = gray;
                }
            } else {
                if super::loading::likely_slow(doc.pending_layout_bytes(Location::Exact(0), &[], 0))
                {
                    super::loading::show(context);
                }
                current_page = doc.resolve_location(Location::Exact(0))?;
                exact_position = current_page;

                info.reader = Some(ReaderInfo {
                    at_start: true,
                    // The start itself: the first page drawn may begin after counted text.
                    current_page: 0,
                    pages_count,
                    ..Default::default()
                });
            }

            hub.send(Event::Update(UpdateMode::Full)).ok();

            Some(Reader {
                id,
                rect,
                children: Vec::new(),
                doc: Arc::new(Mutex::new(doc)),
                cache: BTreeMap::new(),
                chunks: Vec::new(),
                text: FxHashMap::default(),
                annotations: FxHashMap::default(),
                noninverted_regions: FxHashMap::default(),
                focus: None,
                search: None,
                search_direction: LinearDir::Forward,
                held_buttons: FxHashSet::default(),
                selection: None,
                target_annotation: None,
                history: VecDeque::new(),
                state: State::Idle,
                info,
                current_page,
                exact_position,
                relayout_anchor: None,
                pages_count,
                synthetic,
                page_turns: 0,
                pages_since_save: 0,
                marks_changed: false,
                contrast,
                ephemeral: false,
                finished,
                progress_bar,
                loading_indicator_shown: Cell::new(false),
                chapter_count_layout: None,
                chapter_counts: BTreeMap::new(),
                chapter_count_generation: 0,
                pagination: None,
                book_turns: pagination::BookTurns::default(),
                chapter_count_page: None,
                chapter_count_worker: None,
                prefetch_generation: 0,
                margin_applied: margin_width != DEFAULT_MARGIN_WIDTH,
                chapter: RefCell::new(Chapter::default()),
                time_format: context.settings.time_format.clone(),
                chapter_endpoint_lookahead_files: context
                    .settings
                    .reader
                    .chapter_endpoint_lookahead_files,
                dirty_clock: RefCell::new(false),
                font_size,
            })
        });
        reader
    }

    pub fn from_html(
        rect: Rectangle,
        html: &str,
        link_uri: Option<&str>,
        hub: &Hub,
        context: &mut Context,
    ) -> Reader {
        let id = ID_FEEDER.next();

        let mut info = Info {
            file: FileInfo {
                path: PathBuf::from(MEM_SCHEME),
                kind: "html".to_string(),
                size: html.len() as u64,
            },
            ..Default::default()
        };

        let mut doc = HtmlDocument::new_from_memory(html);
        let (width, height) = context.display.dims;
        let font_size = context.settings.reader.font_size;
        doc.layout(width, height, font_size, CURRENT_DEVICE.dpi);
        doc.set_font_weight(context.settings.reader.font_weight);
        let margin_width = context.settings.reader.margin_width.max(4);
        doc.set_margin_width(margin_width, false);
        let pages_count = doc.pages_count();
        info.title = doc.title().unwrap_or_default();
        let mut progress_bar = context.settings.reader.progress_bar.clone();
        progress_bar.enabled = false;

        let mut current_page = 0;
        if let Some(link_uri) = link_uri {
            let mut loc = Location::Exact(0);
            while let Some((links, offset)) = doc.links(loc) {
                if links.iter().any(|link| link.text == link_uri) {
                    current_page = offset;
                    break;
                }
                loc = Location::Next(offset);
            }
        }

        hub.send(Event::Update(UpdateMode::Partial)).ok();

        Reader {
            id,
            rect,
            children: Vec::new(),
            doc: Arc::new(Mutex::new(Box::new(doc))),
            cache: BTreeMap::new(),
            chunks: Vec::new(),
            text: FxHashMap::default(),
            annotations: FxHashMap::default(),
            noninverted_regions: FxHashMap::default(),
            focus: None,
            search: None,
            search_direction: LinearDir::Forward,
            held_buttons: FxHashSet::default(),
            selection: None,
            target_annotation: None,
            history: VecDeque::new(),
            state: State::Idle,
            info,
            current_page,
            exact_position: current_page,
            relayout_anchor: None,
            pages_count,
            synthetic: true,
            page_turns: 0,
            pages_since_save: 0,
            marks_changed: false,
            contrast: Contrast::default(),
            ephemeral: true,
            finished: false,
            progress_bar,
            loading_indicator_shown: Cell::new(false),
            chapter_count_layout: None,
            chapter_counts: BTreeMap::new(),
            chapter_count_generation: 0,
            pagination: None,
            book_turns: pagination::BookTurns::default(),
            chapter_count_page: None,
            chapter_count_worker: None,
            prefetch_generation: 0,
            margin_applied: true,
            chapter: RefCell::new(Chapter::default()),
            time_format: context.settings.time_format.clone(),
            chapter_endpoint_lookahead_files: context
                .settings
                .reader
                .chapter_endpoint_lookahead_files,
            dirty_clock: RefCell::new(false),
            font_size,
        }
    }

    fn load_pixmap(&mut self, location: usize) {
        if self.cache.contains_key(&location) {
            return;
        }

        let mut doc = self.doc.locked();
        let dims = doc.dims(location).unwrap_or((3.0, 4.0));
        let scale = scaling_factor(&self.rect, dims);
        if let Some((pixmap, _)) = doc.pixmap(
            Location::Exact(location),
            scale,
            CURRENT_DEVICE.color_samples(),
        ) {
            let frame = pixmap.rect();
            self.cache.insert(
                location,
                Resource {
                    pixmap,
                    frame,
                    scale,
                },
            );
        } else {
            let width = (dims.0 as f32 * scale).max(1.0) as u32;
            let height = (dims.1 as f32 * scale).max(1.0) as u32;
            let pixmap = Pixmap::empty(width, height, CURRENT_DEVICE.color_samples());
            let frame = pixmap.rect();
            self.cache.insert(
                location,
                Resource {
                    pixmap,
                    frame,
                    scale,
                },
            );
        }
    }

    fn load_text(&mut self, location: usize) {
        if self.text.contains_key(&location) {
            return;
        }

        let mut doc = self.doc.locked();
        let loc = Location::Exact(location);
        let words = doc.words(loc).map(|(words, _)| words).unwrap_or_default();
        self.text.insert(location, words);
    }

    fn show_loading_for(&self, loc: Location, rq: &mut RenderQueue, context: &mut Context) {
        if self.loading_indicator_shown.get() {
            return;
        }
        let bytes = {
            match self.doc.try_lock() {
                Ok(mut doc) => {
                    // Only foreground page layout warrants a loading indicator.
                    doc.pending_layout_bytes(loc, &[], 0)
                }
                // An active prefetch can hold the document while paginating. Put
                // feedback up before waiting for that lock on the UI thread.
                Err(std::sync::TryLockError::WouldBlock) => super::loading::SLOW_SOURCE_BYTES,
                Err(std::sync::TryLockError::Poisoned(error)) => panic!("{error}"),
            }
        };
        if super::loading::likely_slow(bytes) {
            super::loading::show(context);
            self.loading_indicator_shown.set(true);
            // Also erase feedback on unsuccessful navigation.
            rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
        }
    }

    fn go_to_page(
        &mut self,
        location: usize,
        record: bool,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if location != self.current_page {
            self.interrupt_chapter_count();
        }
        self.show_loading_for(Location::Exact(location), rq, context);
        let loc = {
            let mut doc = self.doc.locked();
            doc.resolve_location(Location::Exact(location))
        };

        if let Some(location) = loc {
            if record {
                self.history.push_back(self.current_page);
                if self.history.len() > HISTORY_SIZE {
                    self.history.pop_front();
                }
            }

            if let Some(ref mut s) = self.search {
                s.current_page = s.highlights.range(..=location).count().saturating_sub(1);
            }

            self.current_page = location;
            self.relayout_anchor = None;
            let mode = self.get_update_mode(true, context);
            self.update(Some(mode), hub, rq, context);
            self.update_bottom_bar(rq);

            if self.search.is_some() {
                self.update_results_bar(rq);
            }
        }
        self.resume_chapter_count(hub, context);
    }

    fn go_to_chapter(
        &mut self,
        dir: CycleDir,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let current_page = self.current_page;
        self.interrupt_chapter_count();
        // Resolve the current chapter first on a backward jump. Reuse the
        // selected target for the loading indicator and the actual navigation.
        let (chapter_start, target) = {
            let mut doc = self.doc.locked();
            let toc = self.toc().or_else(|| doc.toc()).unwrap_or_default();
            let start = if dir == CycleDir::Previous && !toc.is_empty() {
                doc.chapter(current_page, &toc)
                    .and_then(|(chapter, _, _)| doc.resolve_location(chapter.location.clone()))
                    .filter(|offset| *offset < current_page)
            } else {
                None
            };
            let target = if start.is_none() && !toc.is_empty() {
                doc.chapter_relative(current_page, dir, &toc)
                    .map(|entry| entry.location.clone())
            } else {
                None
            };
            (start, target)
        };
        let loc = chapter_start.or_else(|| {
            let target = target?;
            self.show_loading_for(target.clone(), rq, context);
            self.doc.locked().resolve_location(target)
        });
        if let Some(location) = loc {
            self.go_to_page(location, true, hub, rq, context);
        }
        self.resume_chapter_count(hub, context);
    }

    fn go_to_last_page(&mut self, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        if let Some(location) = self.history.pop_back() {
            self.go_to_page(location, false, hub, rq, context);
        }
    }

    fn go_to_neighbor(
        &mut self,
        dir: CycleDir,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if self.chunks.is_empty() {
            return;
        }

        self.interrupt_chapter_count();
        self.show_loading_for(
            match dir {
                CycleDir::Next => Location::Next(self.current_page),
                CycleDir::Previous => Location::Previous(self.current_page),
            },
            rq,
            context,
        );
        let current_page = self.current_page;

        let loc = {
            let neighloc = match dir {
                CycleDir::Previous => Location::Previous(current_page),
                CycleDir::Next => Location::Next(current_page),
            };
            let mut doc = self.doc.locked();
            doc.resolve_location(neighloc)
        };
        match loc {
            Some(location) if location != current_page => {
                if let Some(ref mut s) = self.search {
                    s.current_page = s.highlights.range(..=location).count().saturating_sub(1);
                }

                self.carry_chapter_count(current_page, location, dir);
                self.current_page = location;
                self.relayout_anchor = None;
                let mode = self.get_update_mode(true, context);
                self.update(Some(mode), hub, rq, context);
                self.update_bottom_bar(rq);

                if self.search.is_some() {
                    self.update_results_bar(rq);
                }
            }
            _ => match dir {
                CycleDir::Next => {
                    self.finished = true;
                    let action = if self.ephemeral {
                        FinishedAction::Close
                    } else {
                        context.settings.reader.finished
                    };
                    match action {
                        FinishedAction::Notify => {
                            context.notices.push("Pas de page suivante.".to_string());
                        }
                        FinishedAction::Close => {
                            self.quit(context);
                            hub.send(Event::Back).ok();
                        }
                    }
                }
                CycleDir::Previous => {
                    if self.ephemeral {
                        self.quit(context);
                        hub.send(Event::Back).ok();
                    } else {
                        context.notices.push("Pas de page précédente.".to_string());
                    }
                }
            },
        }
        self.resume_chapter_count(hub, context);
    }

    /// Shows the image under `center` in the image viewer, if there is one.
    fn open_image_at(&mut self, center: Point, rq: &mut RenderQueue, context: &Context) -> bool {
        let found = self.chunks.iter().find_map(|chunk| {
            let offset = center - chunk.position + chunk.frame.min;
            let point = pt!(
                (offset.x as f32 / chunk.scale) as i32,
                (offset.y as f32 / chunk.scale) as i32
            );
            self.doc
                .lock()
                .ok()?
                .image_at(Location::Exact(chunk.location), point)
        });
        let Some((path, picture)) = found else {
            return false;
        };
        self.show_image(&path, picture, rq, context);
        true
    }

    fn show_image(
        &mut self,
        path: &str,
        picture: Picture,
        rq: &mut RenderQueue,
        context: &Context,
    ) {
        match ImageViewer::new(self.rect, picture, context.display.rotation, rq) {
            Some(viewer) => self.children.push(Box::new(viewer) as Box<dyn View>),
            None => eprintln!("Can't show image {}.", path),
        }
    }

    fn close_footnote_popup(&mut self, rq: &mut RenderQueue) {
        if let Some(index) = locate_by_id(self, ViewId::FootnotePopup) {
            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
        }
    }

    #[inline]
    fn update_noninverted_regions(&mut self, inverted: bool) {
        self.noninverted_regions.clear();
        if inverted {
            for chunk in &self.chunks {
                if let Some((images, _)) = self.doc.locked().images(Location::Exact(chunk.location))
                {
                    let large_images: Vec<Boundary> = images
                        .iter()
                        .filter(|img| {
                            img.width() > 0.25 * self.rect.width() as f32
                                && img.height() > 0.25 * self.rect.height() as f32
                        })
                        .cloned()
                        .collect();
                    self.noninverted_regions
                        .insert(chunk.location, large_images);
                }
            }
        }
    }

    fn get_update_mode(&self, check_chapter_start: bool, context: &Context) -> UpdateMode {
        let pair = context
            .settings
            .reader
            .refresh_rate
            .by_kind
            .get(&self.info.file.kind)
            .unwrap_or_else(|| &context.settings.reader.refresh_rate.global);
        let refresh_rate = if context.fb.inverted() {
            pair.inverted
        } else {
            pair.regular
        };
        // if due for full refresh
        if refresh_rate > 0 && self.page_turns + 1 >= refresh_rate as usize
           ||
           // or start of chapter
           check_chapter_start && context.settings.reader.refresh_rate.chapter_start
           && self.page_turns > 1 // ignore recent refresh and very short chapters
           && self.chapter().progress == 0.0
        {
            UpdateMode::Full
        } else {
            UpdateMode::Partial
        }
    }

    fn update(
        &mut self,
        update_mode: Option<UpdateMode>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        self.prefetch_generation = ID_FEEDER.next();
        self.show_loading_for(Location::Exact(self.current_page), rq, context);
        let update_mode = update_mode.unwrap_or_else(|| self.get_update_mode(false, context));
        if update_mode == UpdateMode::Full {
            self.page_turns = 0;
        } else if update_mode == UpdateMode::Partial {
            self.page_turns += 1;
        }

        self.chunks.clear();
        let location = self.current_page;

        self.load_pixmap(location);
        self.load_text(location);
        let Resource { frame, scale, .. } = self.cache[&location];
        let dx = (self.rect.width() - frame.width()) as i32 / 2;
        let dy = (self.rect.height() - frame.height()) as i32 / 2;
        self.chunks.push(RenderChunk {
            frame,
            location,
            position: pt!(dx, dy),
            scale,
        });

        rq.add(RenderData::new(self.id, self.rect, update_mode));
        hub.send(Event::PersistLayout(self.id, self.prefetch_generation))
            .ok();
        let first_location = self
            .chunks
            .first()
            .map(|c| c.location)
            .expect("a chunk was just pushed");
        let last_location = self
            .chunks
            .last()
            .map(|c| c.location)
            .expect("a chunk was just pushed");

        while self.cache.len() > 3 {
            let left_count = self.cache.range(..first_location).count();
            let right_count = self.cache.range(last_location + 1..).count();
            let extremum = if left_count >= right_count {
                self.cache
                    .keys()
                    .next()
                    .cloned()
                    .expect("the cache holds more than three pages")
            } else {
                self.cache
                    .keys()
                    .next_back()
                    .cloned()
                    .expect("the cache holds more than three pages")
            };
            self.cache.remove(&extremum);
        }

        self.prepare_chapter_count(hub, context);
        self.update_annotations();
        self.update_noninverted_regions(context.fb.inverted());

        // The event loop drains this only after submitting the visible
        // page's render queue. Speculative work cannot win its mutex first.
        hub.send(Event::Prefetch(
            self.id,
            self.prefetch_generation,
            first_location,
            last_location,
        ))
        .ok();
    }

    fn toggle_inverted(&mut self, rq: &mut RenderQueue, context: &mut Context) {
        let inverted = !context.fb.inverted();
        self.update_noninverted_regions(inverted);
        context.fb.toggle_inverted();
        context.settings.inverted = inverted;
        rq.add(RenderData::new(
            self.id(),
            context.fb.rect(),
            UpdateMode::Full,
        ));
    }

    fn reseed(&mut self, rq: &mut RenderQueue, context: &mut Context) {
        if let Some(index) = locate::<TopBar>(self) {
            if let Some(top_bar) = self.child_mut(index).downcast_mut::<TopBar>() {
                top_bar.reseed(rq, context);
            }
        }

        self.update_sync_line(rq, context);

        rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
    }

    fn quit(&mut self, context: &mut Context) {
        self.pagination = None;
        self.book_turns.end_preview();
        self.chapter_count_worker = None;
        if let Some(layout) = &self.chapter_count_layout {
            crate::document::epub::cache::finish_library(&layout.cache_root);
        }
        self.chapter_count_page = None;
        self.chapter_count_generation = ID_FEEDER.next();
        if let Some(ref mut s) = self.search {
            s.running.store(false, AtomicOrdering::Relaxed);
        }

        self.save_reading(context);
    }

    /// Records the reading state in the library, the book staying open.
    pub fn save_reading(&mut self, context: &mut Context) {
        if self.ephemeral {
            return;
        }

        if let Some(ref mut r) = self.info.reader {
            if self.info.file.kind == "epub" {
                r.book_turns = (self.progress_bar.book_turns
                    != context.settings.reader.progress_bar.book_turns)
                    .then_some(self.progress_bar.book_turns);
            }
            let mut doc = self.doc.locked();
            // The last one saved first: another would move the position back. Then the exact
            // one, for the page read on from and come back to.
            if kept_position(&mut **doc, r.current_page, self.current_page) != r.current_page {
                r.current_page = kept_position(&mut **doc, self.exact_position, self.current_page);
            }
            // For good: coming back to the start does not make the book new again.
            r.at_start = r.at_start && !self.finished && doc.is_start(r.current_page);
            drop(doc);
            r.pages_count = self.pages_count;
            r.finished = self.finished;
            r.dithered = context.fb.dithered();

            r.rotation = Some(CURRENT_DEVICE.to_canonical(context.display.rotation));

            if (self.contrast.exponent - DEFAULT_CONTRAST_EXPONENT).abs() > f32::EPSILON {
                r.contrast_exponent = Some(self.contrast.exponent);
                if (self.contrast.gray - DEFAULT_CONTRAST_GRAY).abs() > f32::EPSILON {
                    r.contrast_gray = Some(self.contrast.gray);
                } else {
                    r.contrast_gray = None;
                }
            } else {
                r.contrast_exponent = None;
                r.contrast_gray = None;
            }

            context.library.sync_reader_info(&self.info.file.path, r);
        }
    }

    fn process_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        self.loading_indicator_shown.set(false);

        if let Event::Gesture(ref ge) = *evt {
            if only_notifications(&self.children) {
                if let Some((start, end)) = stroke_ends(ge) {
                    if let Some((edge, up)) =
                        edge_swipe(start, end, self.rect, band_width(), has_warmth())
                    {
                        adjust_light(edge, up, self.rect.height() as i32, context);
                        return true;
                    }
                }
            }
        }

        match *evt {
            Event::Gesture(GestureEvent::Rotate { quarter_turns, .. }) if quarter_turns != 0 => {
                let (_, dir) = CURRENT_DEVICE.mirroring_scheme();
                let n = (4 + (context.display.rotation - dir * quarter_turns)) % 4;
                hub.send(Event::Select(EntryId::Rotate(n))).ok();
                true
            }
            Event::Gesture(GestureEvent::Swipe { dir, start, .. }) if self.rect.includes(start) => {
                match dir {
                    Dir::West => self.go_to_neighbor(CycleDir::Next, hub, rq, context),
                    Dir::East => self.go_to_neighbor(CycleDir::Previous, hub, rq, context),
                    Dir::South | Dir::North => (),
                }
                true
            }
            Event::Gesture(GestureEvent::SlantedSwipe { start, dir, .. })
                if self.rect.includes(start) =>
            {
                match dir {
                    DiagDir::NorthEast => self.toggle_inverted(rq, context),
                    DiagDir::SouthWest => {
                        self.quit(context);
                        hub.send(Event::Back).ok();
                    }
                    DiagDir::NorthWest | DiagDir::SouthEast => {
                        let delta = if dir == DiagDir::NorthWest { -1 } else { 1 };
                        let n = (4 + (context.display.rotation + delta)) % 4;
                        hub.send(Event::Select(EntryId::Rotate(n))).ok();
                    }
                }
                true
            }
            Event::Gesture(GestureEvent::Arrow { dir, .. }) => {
                match dir {
                    Dir::West => {
                        if self.search.is_none() {
                            self.go_to_chapter(CycleDir::Previous, hub, rq, context);
                        } else {
                            self.go_to_results_page(0, hub, rq, context);
                        }
                    }
                    Dir::East => {
                        if self.search.is_none() {
                            self.go_to_chapter(CycleDir::Next, hub, rq, context);
                        } else {
                            let last_page = self
                                .search
                                .as_ref()
                                .expect("there is a search in this branch")
                                .highlights
                                .len()
                                .saturating_sub(1);
                            self.go_to_results_page(last_page, hub, rq, context);
                        }
                    }
                    Dir::North => {
                        self.search_direction = LinearDir::Backward;
                        self.toggle_search_bar(true, hub, rq, context);
                    }
                    Dir::South => {
                        self.search_direction = LinearDir::Forward;
                        self.toggle_search_bar(true, hub, rq, context);
                    }
                }
                true
            }
            Event::Gesture(GestureEvent::Corner { dir, .. }) => {
                match dir {
                    DiagDir::NorthWest => self.go_to_bookmark(CycleDir::Previous, hub, rq, context),
                    DiagDir::NorthEast => self.go_to_bookmark(CycleDir::Next, hub, rq, context),
                    DiagDir::SouthEast => match context.settings.reader.bottom_right_gesture {
                        BottomRightGestureAction::ToggleDithered => {
                            hub.send(Event::Select(EntryId::ToggleDithered)).ok();
                        }
                        BottomRightGestureAction::ToggleInverted => {
                            self.toggle_inverted(rq, context);
                        }
                    },
                    DiagDir::SouthWest => {
                        hub.send(Event::ToggleFrontlight).ok();
                    }
                };
                true
            }
            Event::Gesture(GestureEvent::MultiCorner { dir, .. }) => {
                match dir {
                    DiagDir::NorthWest => {
                        self.go_to_annotation(CycleDir::Previous, hub, rq, context)
                    }
                    DiagDir::NorthEast => self.go_to_annotation(CycleDir::Next, hub, rq, context),
                    _ => (),
                }
                true
            }
            Event::Gesture(GestureEvent::Cross(_)) => {
                self.quit(context);
                hub.send(Event::Back).ok();
                true
            }
            Event::Gesture(GestureEvent::Diamond(_)) => {
                self.toggle_bars(None, hub, rq, context);
                true
            }
            Event::Gesture(GestureEvent::HoldButtonShort(code, ..)) => {
                match code {
                    ButtonCode::Backward => {
                        self.go_to_chapter(CycleDir::Previous, hub, rq, context)
                    }
                    ButtonCode::Forward => self.go_to_chapter(CycleDir::Next, hub, rq, context),
                    _ => (),
                }
                self.held_buttons.insert(code);
                true
            }
            Event::Device(DeviceEvent::Button {
                code,
                status: ButtonStatus::Released,
                ..
            }) => {
                if !self.held_buttons.remove(&code) {
                    match code {
                        ButtonCode::Backward => {
                            if self.search.is_none() {
                                self.go_to_neighbor(CycleDir::Previous, hub, rq, context);
                            } else {
                                self.go_to_results_neighbor(CycleDir::Previous, hub, rq, context);
                            }
                        }
                        ButtonCode::Forward => {
                            if self.search.is_none() {
                                self.go_to_neighbor(CycleDir::Next, hub, rq, context);
                            } else {
                                self.go_to_results_neighbor(CycleDir::Next, hub, rq, context);
                            }
                        }
                        _ => (),
                    }
                }
                true
            }
            Event::Device(DeviceEvent::Finger {
                position,
                status: FingerStatus::Motion,
                id,
                ..
            }) if self.state == State::Selection(id) => self.extend_selection(position, rq),
            Event::Device(DeviceEvent::Finger {
                status: FingerStatus::Up,
                position,
                id,
                ..
            }) if self.state == State::Selection(id) => {
                self.state = State::Idle;
                let radius = scale_by_dpi(24.0, CURRENT_DEVICE.dpi) as i32;
                self.toggle_selection_menu(
                    Rectangle::from_disk(position, radius),
                    Some(true),
                    rq,
                    context,
                );
                true
            }
            Event::Gesture(GestureEvent::Tap(center))
                if self.state == State::AdjustSelection && self.rect.includes(center) =>
            {
                self.adjust_selection(center, rq)
            }
            Event::Gesture(GestureEvent::Tap(center)) if self.rect.includes(center) => {
                self.on_tap(center, hub, rq, context)
            }
            Event::Gesture(GestureEvent::HoldFingerShort(center, id))
                if self.rect.includes(center) =>
            {
                self.on_hold(center, id, hub, rq, context)
            }
            Event::Gesture(GestureEvent::HoldFingerLong(center, _))
                if self.rect.includes(center) =>
            {
                if self.on_turn_label(center, &mut context.fonts) {
                    return true;
                }
                let mut text = self.selected_text();
                // A highlight held has its menu open already, and no selection: the word under
                // the finger, as on plain text.
                if text.is_none() && locate_by_id(self, ViewId::AnnotationMenu).is_some() {
                    if let Some((word, _)) = self.word_at(center) {
                        if let Some(annot) = self.annotation_of(word.location) {
                            self.toggle_annotation_menu(
                                &annot,
                                Rectangle::default(),
                                Some(false),
                                rq,
                                context,
                            );
                            text = Some(word.text);
                        }
                    }
                }
                if let Some(text) = text {
                    self.look_up(&text, hub);
                }
                self.drop_selection();
                true
            }
            Event::Update(mode) => {
                self.update(Some(mode), hub, rq, context);
                true
            }
            Event::PersistLayout(reader, generation) => {
                if reader == self.id && generation == self.prefetch_generation {
                    if let Ok(mut doc) = self.doc.try_lock() {
                        doc.flush_layout_cache();
                    } else {
                        let doc = self.doc.clone();
                        thread::spawn(move || {
                            doc.locked().flush_layout_cache();
                        });
                    }
                }
                true
            }
            Event::Prefetch(reader, generation, first, last) => {
                if reader == self.id && generation == self.prefetch_generation {
                    let doc = self.doc.clone();
                    let hub = hub.clone();
                    thread::spawn(move || {
                        // A foreground request already using the document wins.
                        let Ok(mut doc) = doc.try_lock() else {
                            return;
                        };
                        let next = doc.prefetch_neighbor(Location::Next(last));
                        let previous = doc.prefetch_neighbor(Location::Previous(first));
                        drop(doc);
                        if let Some(location) = next {
                            hub.send(Event::LoadPixmap(reader, generation, location))
                                .ok();
                        }
                        if let Some(location) = previous {
                            hub.send(Event::LoadPixmap(reader, generation, location))
                                .ok();
                        }
                    });
                }
                true
            }
            Event::LoadPixmap(reader, generation, location) => {
                if reader == self.id && generation == self.prefetch_generation {
                    self.load_pixmap(location);
                }
                true
            }
            Event::StartPagination(reader, generation, page) => {
                if reader == self.id
                    && generation == self.chapter_count_generation
                    && page == self.current_page
                {
                    self.start_pagination(hub, context);
                }
                true
            }
            Event::PaginationFinished(reader, id, ref index) => {
                if reader != self.id || self.pagination.as_ref().map(|pass| pass.id) != Some(id) {
                    return true;
                }
                let newly_counted = !self.book_turns.has_counts();
                let previous = self.current_chapter_turns();
                self.book_turns.set_index(index);
                let chapter_changed = previous != self.current_chapter_turns();
                if chapter_changed {
                    self.refresh_chapter_label(rq);
                }
                if (newly_counted || (chapter_changed && !self.progress_bar.book_turns))
                    && self.has_progress_bar()
                    && self.book_turns.turns().is_some()
                {
                    if newly_counted && !self.progress_bar.book_turns {
                        self.book_turns.preview(hub.clone(), reader, id);
                    }
                    self.refresh_footer(rq);
                }
                true
            }
            Event::EndBookTurnsPreview(reader, id) => {
                if reader == self.id
                    && self.pagination.as_ref().map(|pass| pass.id) == Some(id)
                    && self.book_turns.end_preview()
                    && self.has_progress_bar()
                {
                    self.refresh_footer(rq);
                }
                true
            }
            Event::ChapterTurnsReady(reader, generation, page, turns) => {
                if reader == self.id
                    && generation == self.chapter_count_generation
                    && page == self.current_page
                {
                    if turns.is_some()
                        || self.chapter_counts.get(&page).copied().flatten().is_none()
                    {
                        self.chapter_counts.insert(page, turns);
                    }
                    // Refresh only the chapter label/footer, without starting
                    // navigation, prefetch or another counting request.
                    self.refresh_chapter_label(rq);
                    if self.has_progress_bar()
                        && !self.book_turns.showing_book(self.progress_bar.book_turns)
                    {
                        self.refresh_footer(rq);
                    }
                }
                true
            }
            Event::Submit(ViewId::GoToPageInput, ref text) => {
                self.go_to_typed_page(text, hub, rq, context)
            }
            Event::Submit(ViewId::GoToResultsPageInput, ref text) => {
                if let Ok(index) = text.parse::<usize>() {
                    self.go_to_results_page(index.saturating_sub(1), hub, rq, context);
                }
                true
            }
            Event::Submit(ViewId::NamePageInput, ref text) => {
                if !text.is_empty() {
                    if let Some(ref mut r) = self.info.reader {
                        r.page_names.insert(self.current_page, text.to_string());
                    }
                }
                self.toggle_keyboard(false, None, hub, rq, context);
                true
            }
            Event::Submit(ViewId::EditNoteInput, ref note) => {
                self.save_note(note, hub, rq, context)
            }
            Event::Submit(ViewId::ReaderSearchInput, ref text) => {
                match make_query(text) {
                    Some(query) => {
                        self.search(text, query, hub, rq, context);
                        self.toggle_keyboard(false, None, hub, rq, context);
                        self.toggle_results_bar(true, rq, context);
                    }
                    None => {
                        context.notices.push("Recherche non valide.".to_string());
                    }
                }
                true
            }
            Event::Page(dir) => {
                self.go_to_neighbor(dir, hub, rq, context);
                true
            }
            Event::GoTo(location) | Event::Select(EntryId::GoTo(location)) => {
                self.go_to_page(location, true, hub, rq, context);
                true
            }
            Event::GoToLocation(ref location) => {
                self.show_loading_for(location.clone(), rq, context);
                let offset_opt = {
                    let mut doc = self.doc.locked();
                    doc.resolve_location(location.clone())
                };
                if let Some(offset) = offset_opt {
                    self.go_to_page(offset, true, hub, rq, context);
                }
                true
            }
            Event::Chapter(dir) => {
                self.go_to_chapter(dir, hub, rq, context);
                true
            }
            Event::ResultsPage(dir) => {
                self.go_to_results_neighbor(dir, hub, rq, context);
                true
            }
            Event::Toggle(ViewId::Scrubber) => {
                self.toggle_page_slider(rq);
                true
            }
            Event::Toggle(ViewId::GoToPage) => {
                self.toggle_go_to_page(None, ViewId::GoToPage, hub, rq, context);
                true
            }
            Event::Toggle(ViewId::GoToResultsPage) => {
                self.toggle_go_to_page(None, ViewId::GoToResultsPage, hub, rq, context);
                true
            }
            Event::Slider(SliderId::Scrubber, _page, FingerStatus::Down) => {
                if let Some(index) = locate::<Scrubber>(self) {
                    self.children[index].expect_mut::<Scrubber>().activate(rq);
                }
                true
            }
            Event::Slider(SliderId::Scrubber, page, FingerStatus::Up) => {
                let loc = if self.synthetic {
                    (page * BYTES_PER_PAGE as f32) as usize
                } else {
                    (page as usize).saturating_sub(1)
                }
                .min(self.pages_count.saturating_sub(1));
                self.go_to_page(loc, true, hub, rq, context);
                // The screen reached may start before the page asked for: keep showing that one.
                if let Some(index) = locate::<Scrubber>(self) {
                    self.children[index]
                        .expect_mut::<Scrubber>()
                        .set_target(page, rq);
                }
                true
            }
            Event::ToggleNear(ViewId::TitleMenu, rect) => {
                self.toggle_title_menu(rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::MainMenu, rect) => {
                toggle_main_menu(self, rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::BatteryMenu, rect) => {
                toggle_battery_menu(self, rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::WifiMenu, rect) => {
                toggle_wifi_menu(self, rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::ClockMenu, rect) => {
                toggle_clock_menu(self, rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::SearchMenu, rect) => {
                self.toggle_search_menu(rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::FontFamilyMenu, rect) => {
                self.toggle_font_family_menu(rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::TextAlignMenu, rect) => {
                self.toggle_text_align_menu(rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::PageMenu, rect) => {
                self.toggle_page_menu(rect, None, rq, context);
                true
            }
            Event::Close(ViewId::MainMenu) => {
                toggle_main_menu(self, Rectangle::default(), Some(false), rq, context);
                true
            }
            Event::Close(ViewId::SearchBar) => {
                self.stop_search(rq);
                if self.search.is_none() {
                    self.toggle_results_bar(false, rq, context);
                    self.toggle_search_bar(false, hub, rq, context);
                }
                self.update(Some(UpdateMode::Partial), hub, rq, context);
                true
            }
            Event::Close(ViewId::GoToPage) => {
                self.toggle_go_to_page(Some(false), ViewId::GoToPage, hub, rq, context);
                true
            }
            Event::Close(ViewId::GoToResultsPage) => {
                self.toggle_go_to_page(Some(false), ViewId::GoToResultsPage, hub, rq, context);
                true
            }
            Event::Close(ViewId::SelectionMenu) => {
                if self.state == State::Idle && self.target_annotation.is_none() {
                    if let Some(rect) = self.selection_rect() {
                        self.drop_selection();
                        rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                    }
                }
                false
            }
            Event::Close(ViewId::EditNote) => {
                self.toggle_edit_note(None, Some(false), hub, rq, context);
                if let Some(rect) = self.selection_rect() {
                    self.drop_selection();
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                }
                self.target_annotation = None;
                false
            }
            Event::Close(ViewId::FootnotePopup) => {
                self.close_footnote_popup(rq);
                true
            }
            Event::OpenNoteImage(ref path) => {
                let picture = self.doc.locked().picture(path);
                self.close_footnote_popup(rq);
                if let Some(picture) = picture {
                    self.show_image(path, picture, rq, context);
                }
                true
            }
            Event::Close(ViewId::NamePage) => {
                self.toggle_keyboard(false, None, hub, rq, context);
                false
            }
            Event::Show(ViewId::TableOfContents) => {
                if locate_by_id(self, ViewId::TableOfContents).is_none() {
                    if let Some(view) = self.toc_view() {
                        self.toggle_bars(Some(false), hub, rq, context);
                        rq.add(RenderData::new(view.id(), *view.rect(), UpdateMode::Gui));
                        self.children.push(Box::new(view));
                    }
                }
                true
            }
            Event::Close(ViewId::TableOfContents) => {
                if let Some(index) = locate_by_id(self, ViewId::TableOfContents) {
                    let rect = *self.child(index).rect();
                    self.children.remove(index);
                    rq.add(RenderData::expose(rect, UpdateMode::Gui));
                }
                true
            }
            Event::Select(EntryId::Annotations) => {
                self.toggle_bars(Some(false), hub, rq, context);
                let mut starts = self
                    .annotations
                    .values()
                    .flatten()
                    .map(|annot| annot.selection[0])
                    .collect::<Vec<TextLocation>>();
                starts.sort();
                let active_range = starts.first().cloned().zip(starts.last().cloned());
                if let Some(mut annotations) =
                    self.info.reader.as_ref().map(|r| &r.annotations).cloned()
                {
                    annotations.sort_by(|a, b| a.selection[0].cmp(&b.selection[0]));
                    let html = annotations_as_html(&annotations, active_range);
                    let link_uri = annotations
                        .iter()
                        .filter(|annot| annot.selection[0].location() <= self.current_page)
                        .max_by_key(|annot| annot.selection[0])
                        .map(|annot| format!("@{}", annot.selection[0].location()));
                    hub.send(Event::OpenHtml(html, link_uri)).ok();
                }
                true
            }
            Event::Select(EntryId::Bookmarks) => {
                self.toggle_bars(Some(false), hub, rq, context);
                if let Some(bookmarks) = self.info.reader.as_ref().map(|r| &r.bookmarks) {
                    let html = bookmarks_as_html(bookmarks, self.current_page, self.synthetic);
                    let link_uri = bookmarks
                        .range(..=self.current_page)
                        .next_back()
                        .map(|index| format!("@{}", index));
                    hub.send(Event::OpenHtml(html, link_uri)).ok();
                }
                true
            }
            Event::Show(ViewId::SearchBar) => {
                self.toggle_search_bar(true, hub, rq, context);
                true
            }
            Event::ShowSearchResults => {
                if let Some(i) = locate::<SearchResults>(self) {
                    self.children.remove(i);
                }
                self.toggle_keyboard(false, None, hub, rq, context);
                self.toggle_bars(Some(false), hub, rq, context);
                if let Some(ref s) = self.search {
                    let list = SearchResults::new(
                        self.rect,
                        s.query.clone(),
                        s.hits.clone(),
                        !s.running.load(AtomicOrdering::Relaxed),
                        s.list_page,
                    );
                    list.refresh(rq);
                    self.children.push(Box::new(list));
                }
                true
            }
            Event::StopListSearch => {
                if let Some(ref s) = self.search {
                    s.running.store(false, AtomicOrdering::Relaxed);
                }
                if let Some(i) = locate::<SearchResults>(self) {
                    let list = self.children[i].expect_mut::<SearchResults>();
                    list.complete = true;
                    list.refresh(rq);
                } else {
                    self.update_results_bar(rq);
                    self.update(Some(UpdateMode::Gui), hub, rq, context);
                }
                true
            }
            Event::CloseListSearch => {
                self.toggle_bars(Some(false), hub, rq, context);
                if let Some(i) = locate::<SearchResults>(self) {
                    self.children.remove(i);
                }
                if let Some(s) = self.search.take() {
                    s.running.store(false, AtomicOrdering::Relaxed);
                }
                self.toggle_search_bar(false, hub, rq, context);
                self.update(Some(UpdateMode::Partial), hub, rq, context);
                true
            }
            Event::HideSearchResults | Event::OpenSearchHit(_) => {
                if let Some(i) = locate::<SearchResults>(self) {
                    if let Some(ref mut s) = self.search {
                        s.list_page = self.children[i].expect_ref::<SearchResults>().page;
                    }
                    self.children.remove(i);
                }
                if let Event::OpenSearchHit(index) = *evt {
                    if let Some(hit) = self
                        .search
                        .as_ref()
                        .and_then(|s| s.hits.get(index))
                        .cloned()
                    {
                        self.go_to_page(hit.location, true, hub, rq, context);
                    }
                }
                self.update(Some(UpdateMode::Partial), hub, rq, context);
                self.toggle_bars(Some(true), hub, rq, context);
                self.toggle_results_bar(true, rq, context);
                true
            }
            Event::SearchHit(generation, ref hit, ref rects) => {
                if self.search.as_ref().map(|s| s.generation) != Some(generation) {
                    return true;
                }
                if let Some(ref mut s) = self.search {
                    if s.generation != generation {
                        return true;
                    }
                    s.delivery_ready.store(true, AtomicOrdering::Release);
                    s.highlights
                        .entry(hit.location)
                        .or_default()
                        .push(rects.clone());
                    s.hits.push(hit.clone());
                    s.results_count += 1;
                }
                if let Some(i) = locate::<SearchResults>(self) {
                    let list = self.children[i].expect_mut::<SearchResults>();
                    list.append(hit.clone(), rq);
                } else {
                    self.update_results_bar(rq);
                }
                true
            }
            Event::SearchFinished(generation) => {
                if self.search.as_ref().map(|s| s.generation) != Some(generation) {
                    return true;
                }
                if let Some(i) = locate::<SearchResults>(self) {
                    let list = self.children[i].expect_mut::<SearchResults>();
                    list.complete = true;
                    list.refresh(rq);
                } else {
                    self.update_results_bar(rq);
                    self.update(Some(UpdateMode::Gui), hub, rq, context);
                }
                true
            }
            Event::Select(EntryId::AnnotateSelection) => {
                self.toggle_edit_note(None, Some(true), hub, rq, context);
                true
            }
            Event::Select(EntryId::HighlightSelection) => {
                if let Some(sel) = self.drop_selection() {
                    // Empty when a new layout left the words off the page: the mark stays.
                    let text = self.text_excerpt([sel.start, sel.end]).unwrap_or_default();
                    if text.is_empty() {
                        eprintln!(
                            "Can't get the excerpt of a highlight: its selection is off the page."
                        );
                    }
                    if let Some(r) = self.info.reader.as_mut() {
                        r.annotations.push(Annotation {
                            selection: [sel.start, sel.end],
                            note: String::new(),
                            text,
                            modified: clock::local_now(),
                        });
                    }
                    if let Some(rect) = self.text_rect([sel.start, sel.end]) {
                        rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                    }
                    self.marks_changed = true;
                    self.update_annotations();
                }

                true
            }
            Event::SaveReading => {
                self.save_reading(context);
                context.library.flush_reading_states();
                true
            }
            Event::Select(EntryId::ReaderHubSync) => {
                self.save_reading(context);
                context.library.flush();
                reader_hub::ui::sync_from_reader(context);
                // The sync line says it already.
                if locate::<SyncLine>(self).is_none() {
                    context.notices.push("Synchronisation…".to_string());
                }
                true
            }
            Event::Select(EntryId::ReaderHubPosition(choice)) => {
                if let Some(proposal) = reader_hub::ui::answer(context) {
                    match choice {
                        Choice::Go => {
                            self.go_to_page(proposal.offset, true, hub, rq, context);
                            self.keep_received(proposal.offset, context);
                        }
                        Choice::Stay => {
                            // Chosen over another position: sent, even from the start.
                            if let Some(ref mut r) = self.info.reader {
                                r.at_start = false;
                            }
                            self.save_reading(context);
                            context.library.flush();
                        }
                    }
                    reader_hub::ui::send_answer(context, proposal, choice);
                }
                true
            }
            Event::Select(EntryId::SaveToReadeck(ref url)) => {
                // The link starts a sync, which reads the position from the library.
                self.save_reading(context);
                reader_hub::ui::save_link(context, url);
                hub.send(Event::Notify(
                    "Lien gardé, envoi à la prochaine synchronisation".to_string(),
                ))
                .ok();
                true
            }
            Event::Select(EntryId::DefineSelection) => {
                if let Some(text) = self.selected_text() {
                    self.look_up(&text, hub);
                }
                self.drop_selection();
                true
            }
            Event::Select(EntryId::DefineAnnotation(sel)) => {
                if let Some(text) = self.highlighted_text(sel) {
                    self.look_up(&text, hub);
                }
                true
            }
            Event::Select(EntryId::SearchForSelection) => {
                if let Some(text) = self.selected_text() {
                    let text = &trim_non_alphanumeric(&first_n_words(&text, 5));
                    match make_query(text) {
                        Some(query) => {
                            self.search(text, query, hub, rq, context);
                        }
                        None => {
                            context.notices.push("Recherche non valide.".to_string());
                        }
                    }
                }
                if let Some(rect) = self.selection_rect() {
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                }
                self.drop_selection();
                true
            }
            Event::Select(EntryId::GoToSelectedPageName) => {
                if let Some(loc) = self.selected_text().and_then(|text| {
                    let end = text
                        .find(|c: char| {
                            !c.is_ascii_digit()
                                && Digit::from_char(c).is_err()
                                && !c.is_ascii_uppercase()
                        })
                        .unwrap_or_else(|| text.len());
                    self.find_page_by_name(&text[..end])
                }) {
                    self.go_to_page(loc, true, hub, rq, context);
                }
                if let Some(rect) = self.selection_rect() {
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                }
                self.drop_selection();
                true
            }
            Event::Select(EntryId::AdjustSelection) => {
                self.state = State::AdjustSelection;
                true
            }
            Event::Select(EntryId::EditAnnotationNote(sel)) => {
                let text = self
                    .find_annotation_ref(sel)
                    .map(|annot| annot.note.clone());
                self.toggle_edit_note(text, Some(true), hub, rq, context);
                // The note being typed has one target: the highlight, not a selection under way.
                if let Some(rect) = self.selection_rect() {
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                }
                self.drop_selection();
                self.target_annotation = Some(sel);
                true
            }
            Event::Select(EntryId::RemoveAnnotationNote(sel)) => {
                if let Some(annot) = self.find_annotation_mut(sel) {
                    annot.note.clear();
                    annot.modified = clock::local_now();
                    self.marks_changed = true;
                    self.update_annotations();
                }
                if let Some(rect) = self.text_rect(sel) {
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                }
                true
            }
            Event::Select(EntryId::RemoveAnnotation(sel)) => {
                if let Some(annotations) = self.info.reader.as_mut().map(|r| &mut r.annotations) {
                    annotations.retain(|annot| {
                        annot.selection[0] != sel[0] || annot.selection[1] != sel[1]
                    });
                    self.marks_changed = true;
                    self.update_annotations();
                }
                if let Some(rect) = self.text_rect(sel) {
                    rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                }
                true
            }
            Event::Select(EntryId::Save) => {
                let doc = self.doc.locked();
                let (path, library_index) =
                    get_save_path(&self.info.title, &self.info.file.kind, context);
                let msg = match doc.save(&path) {
                    Err(e) => format!("{}", e),
                    Ok(()) => {
                        if let Some(index) = library_index {
                            context.reimport(index);
                        }
                        format!("Enregistré : {}.", path)
                    }
                };
                context.notices.push(msg);
                true
            }
            Event::Select(EntryId::SearchDirection(dir)) => {
                self.search_direction = dir;
                true
            }
            Event::Select(EntryId::SetFontFamily(ref font_family)) => {
                self.apply_layout(
                    LayoutSetting::FontFamily(font_family.clone()),
                    hub,
                    rq,
                    context,
                );
                true
            }
            Event::Select(EntryId::SetTextAlign(text_align)) => {
                self.apply_layout(LayoutSetting::TextAlign(text_align), hub, rq, context);
                true
            }
            Event::StepLayout(stepper, up) => {
                if let Some(setting) = stepper.next(up, &context.settings.reader) {
                    self.apply_layout(setting, hub, rq, context);
                }
                true
            }
            Event::ToggleBookStyle => {
                let setting = toggled_book_style(&context.settings.reader);
                self.apply_layout(setting, hub, rq, context);
                true
            }
            Event::EditLayout(stepper) => {
                self.open_layout_value(stepper, hub, rq, context);
                true
            }
            Event::Submit(ViewId::LayoutValueInput(stepper), ref text) => {
                if let Some(setting) = stepper.parse(text, &context.settings.reader) {
                    self.apply_layout(setting, hub, rq, context);
                }
                true
            }
            Event::Close(ViewId::LayoutValue) => {
                self.close_layout_value(rq, context);
                true
            }
            Event::Show(ViewId::LayoutPanel) => {
                self.toggle_layout_panel(true, hub, rq, context);
                true
            }
            Event::Close(ViewId::LayoutPanel) => {
                self.toggle_layout_panel(false, hub, rq, context);
                true
            }
            Event::Select(EntryId::SetPageName) => {
                self.toggle_name_page(None, hub, rq, context);
                true
            }
            Event::Select(EntryId::RemovePageName) => {
                if let Some(ref mut r) = self.info.reader {
                    r.page_names.remove(&self.current_page);
                }
                true
            }
            Event::Select(EntryId::ToggleInverted) => {
                self.toggle_inverted(rq, context);
                true
            }
            Event::Reseed => {
                // The completion event may have arrived while a different view was active.
                if self.info.file.kind == "epub" && !self.book_turns.has_chapter_index() {
                    self.load_page_index();
                }
                if self.chapter_count_page.is_none() {
                    self.prepare_chapter_count(hub, context);
                }
                self.reseed(rq, context);
                true
            }
            Event::ToggleFrontlight => {
                if let Some(index) = locate::<TopBar>(self) {
                    self.child_mut(index)
                        .expect_mut::<TopBar>()
                        .update_frontlight_icon(rq, context);
                }
                true
            }
            Event::Device(DeviceEvent::Button {
                code: ButtonCode::Home,
                status: ButtonStatus::Pressed,
                ..
            }) if locate_by_id(self, ViewId::LayoutPanel).is_some() => {
                self.toggle_layout_panel(false, hub, rq, context);
                true
            }
            Event::Device(DeviceEvent::Button {
                code: ButtonCode::Home,
                status: ButtonStatus::Pressed,
                ..
            }) => {
                self.quit(context);
                hub.send(Event::Back).ok();
                true
            }
            Event::Select(EntryId::Quit)
            | Event::Select(EntryId::Restart)
            | Event::Select(EntryId::Reboot)
            | Event::Back
            | Event::Suspend => {
                self.toggle_layout_panel(false, hub, rq, context);
                self.quit(context);
                false
            }
            Event::Focus(v) => {
                if self.focus != v {
                    if let Some(ViewId::ReaderSearchInput) = v {
                        self.toggle_results_bar(false, rq, context);
                        if let Some(ref mut s) = self.search {
                            s.running.store(false, AtomicOrdering::Relaxed);
                        }
                        self.render_results(rq);
                        self.search = None;
                    }
                    self.focus = v;
                    if v.is_some() {
                        self.toggle_keyboard(true, v, hub, rq, context);
                    }
                }
                true
            }
            Event::WakeUp
                if self.chapter_count_page.is_none() && context.settings.reader.idle_pagination =>
            {
                self.prepare_chapter_count(hub, context);
                false
            }
            Event::ClockTick => {
                if self.has_progress_bar() && self.progress_bar.show_clock {
                    *self.dirty_clock.borrow_mut() = false;
                    self.update(Some(UpdateMode::Gui), hub, rq, context);
                }
                true
            }
            _ => false,
        }
    }
}

impl View for Reader {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        _bus: &mut Bus,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        let page = self.current_page;
        let captured = self.process_event(evt, hub, rq, context);
        // Whatever moved the page counts, a jump as much as a turn.
        if self.current_page != page {
            self.pages_since_save += 1;
        }
        if std::mem::take(&mut self.marks_changed) || self.pages_since_save >= PAGES_PER_SAVE {
            self.pages_since_save = 0;
            hub.send(Event::SaveReading).ok();
        }
        captured
    }

    fn render(&self, fb: &mut dyn Framebuffer, rect: Rectangle, fonts: &mut Fonts) {
        if *self.dirty_clock.borrow() {
            self.update_clock(fb, fonts);
            return;
        }

        fb.draw_rectangle(&rect, WHITE);

        for chunk in &self.chunks {
            let Resource {
                ref pixmap, scale, ..
            } = self.cache[&chunk.location];
            let chunk_rect = chunk.frame - chunk.frame.min + chunk.position;

            if let Some(region_rect) = rect.intersection(&chunk_rect) {
                let chunk_frame = region_rect - chunk.position + chunk.frame.min;
                let chunk_position = region_rect.min;
                fb.draw_framed_pixmap_contrast(
                    pixmap,
                    &chunk_frame,
                    chunk_position,
                    self.contrast.exponent,
                    self.contrast.gray,
                );

                if let Some(rects) = self.noninverted_regions.get(&chunk.location) {
                    for r in rects {
                        let rect = (*r * scale).to_rect() - chunk.frame.min + chunk.position;
                        if let Some(ref image_rect) = rect.intersection(&region_rect) {
                            fb.invert_region(image_rect);
                        }
                    }
                }

                if let Some(groups) = self
                    .search
                    .as_ref()
                    .and_then(|s| s.highlights.get(&chunk.location))
                {
                    for rects in groups {
                        let mut last_rect: Option<Rectangle> = None;
                        for r in rects {
                            let rect = (*r * scale).to_rect() - chunk.frame.min + chunk.position;
                            if let Some(ref search_rect) = rect.intersection(&region_rect) {
                                fb.invert_region(search_rect);
                            }
                            if let Some(last) = last_rect {
                                if rect.max.y.min(last.max.y) - rect.min.y.max(last.min.y)
                                    > rect.height().min(last.height()) as i32 / 2
                                    && (last.max.x < rect.min.x || rect.max.x < last.min.x)
                                {
                                    let space = if last.max.x < rect.min.x {
                                        rect![
                                            last.max.x,
                                            (last.min.y + rect.min.y) / 2,
                                            rect.min.x,
                                            (last.max.y + rect.max.y) / 2
                                        ]
                                    } else {
                                        rect![
                                            rect.max.x,
                                            (last.min.y + rect.min.y) / 2,
                                            last.min.x,
                                            (last.max.y + rect.max.y) / 2
                                        ]
                                    };
                                    if let Some(ref res_rect) = space.intersection(&region_rect) {
                                        fb.invert_region(res_rect);
                                    }
                                }
                            }
                            last_rect = Some(rect);
                        }
                    }
                }

                if let Some(annotations) = self.annotations.get(&chunk.location) {
                    for annot in annotations {
                        let drift = if annot.note.is_empty() {
                            HIGHLIGHT_DRIFT
                        } else {
                            ANNOTATION_DRIFT
                        };
                        let [start, end] = annot.selection;
                        if let Some(text) = self.text.get(&chunk.location) {
                            let mut last_rect: Option<Rectangle> = None;
                            for word in text
                                .iter()
                                .filter(|w| w.location >= start && w.location <= end)
                            {
                                let rect = (word.rect * scale).to_rect() - chunk.frame.min
                                    + chunk.position;
                                if let Some(ref sel_rect) = rect.intersection(&region_rect) {
                                    fb.shift_region(sel_rect, drift);
                                }
                                if let Some(last) = last_rect {
                                    // Are `rect` and `last` on the same line?
                                    if rect.max.y.min(last.max.y) - rect.min.y.max(last.min.y)
                                        > rect.height().min(last.height()) as i32 / 2
                                        && (last.max.x < rect.min.x || rect.max.x < last.min.x)
                                    {
                                        let space = if last.max.x < rect.min.x {
                                            rect![
                                                last.max.x,
                                                (last.min.y + rect.min.y) / 2,
                                                rect.min.x,
                                                (last.max.y + rect.max.y) / 2
                                            ]
                                        } else {
                                            rect![
                                                rect.max.x,
                                                (last.min.y + rect.min.y) / 2,
                                                last.min.x,
                                                (last.max.y + rect.max.y) / 2
                                            ]
                                        };
                                        if let Some(ref sel_rect) = space.intersection(&region_rect)
                                        {
                                            fb.shift_region(sel_rect, drift);
                                        }
                                    }
                                }
                                last_rect = Some(rect);
                            }
                        }
                    }
                }

                if let Some(sel) = self.selection.as_ref() {
                    if let Some(text) = self.text.get(&chunk.location) {
                        let mut last_rect: Option<Rectangle> = None;
                        for word in text
                            .iter()
                            .filter(|w| w.location >= sel.start && w.location <= sel.end)
                        {
                            let rect =
                                (word.rect * scale).to_rect() - chunk.frame.min + chunk.position;
                            if let Some(ref sel_rect) = rect.intersection(&region_rect) {
                                fb.invert_region(sel_rect);
                            }
                            if let Some(last) = last_rect {
                                if rect.max.y.min(last.max.y) - rect.min.y.max(last.min.y)
                                    > rect.height().min(last.height()) as i32 / 2
                                    && (last.max.x < rect.min.x || rect.max.x < last.min.x)
                                {
                                    let space = if last.max.x < rect.min.x {
                                        rect![
                                            last.max.x,
                                            (last.min.y + rect.min.y) / 2,
                                            rect.min.x,
                                            (last.max.y + rect.max.y) / 2
                                        ]
                                    } else {
                                        rect![
                                            rect.max.x,
                                            (last.min.y + rect.min.y) / 2,
                                            last.min.x,
                                            (last.max.y + rect.max.y) / 2
                                        ]
                                    };
                                    if let Some(ref sel_rect) = space.intersection(&region_rect) {
                                        fb.invert_region(sel_rect);
                                    }
                                }
                            }
                            last_rect = Some(rect);
                        }
                    }
                }
            }
        }

        // stop / close button
        if self.ephemeral || self.search.is_some() {
            let dpi = CURRENT_DEVICE.dpi;
            let margin = scale_by_dpi(30.0, dpi) as i32;
            let icon = if let Some(ref s) = self.search {
                if s.running.load(AtomicOrdering::Relaxed) {
                    "stop"
                } else {
                    "close2"
                }
            } else {
                "close2"
            };
            let pixmap = icon_pixmap(icon);
            let pw = pixmap.width as i32;
            let background = rect![
                pt!(self.rect.max.x - 2 * margin - pw, self.rect.min.y),
                pt!(self.rect.max.x, self.rect.min.y + 2 * margin + pw)
            ];
            fb.draw_rectangle(&background, WHITE);
            fb.draw_pixmap(
                pixmap,
                pt!(self.rect.max.x - margin - pw, self.rect.min.y + margin),
            );
        } else if self
            .info
            .reader
            .as_ref()
            .map_or(false, |r| r.bookmarks.contains(&self.current_page))
        {
            let w = self.rect.width() as i32 / 25;
            let a = pt!(self.rect.max.x - w, self.rect.min.y);
            let b = pt!(self.rect.max.x, self.rect.min.y);
            let c = pt!(self.rect.max.x, self.rect.min.y + w);
            fb.draw_triangle(&[a, b, c], GRAY03);
        }

        if self.has_progress_bar() {
            let pb = &self.progress_bar;
            let dpi = CURRENT_DEVICE.dpi;
            let margin = scale_by_dpi(pb.horz_margin as f32, dpi) as i32;
            let y_margin = scale_by_dpi(pb.vert_margin as f32, dpi) as i32;
            let gap = scale_by_dpi(15.0 as f32, dpi) as i32;
            let available_width = self.rect.width() as i32 - 2 * margin;
            let bar_height = scale_by_dpi(pb.height as f32, dpi) as i32;
            let mut bar_width = available_width;
            let mut x = self.rect.min.x as i32 + margin;
            let y = self.rect.max.y as i32 - y_margin; // bottom of progress bar
            if pb.show_clock {
                let clock_space = self.update_clock(fb, fonts) + gap;
                x += clock_space;
                bar_width -= clock_space;
            }
            let font = font_from_style(fonts, &NORMAL_STYLE, dpi);
            let label_width = font.x_heights.0 as i32 * 7;
            bar_width -= label_width + gap;
            let page_size = x + self.current_page as i32 * bar_width / self.pages_count as i32;
            let bar_top = y - (font.x_heights.0 as i32 + bar_height) / 2;
            fb.draw_rounded_rectangle_with_border(
                &rect![pt!(x, bar_top), pt!(x + bar_width, bar_top + bar_height)],
                &CornerSpec::Uniform(bar_height / 2),
                &BorderSpec {
                    thickness: 0,
                    color: GRAY10,
                },
                &|x, _| if x < page_size { GRAY03 } else { GRAY10 },
            );
            let label = if self.info.file.kind == "epub" {
                let book = self.book_turns.showing_book(pb.book_turns);
                let turns = if book {
                    self.book_turns.turns()
                } else {
                    self.current_chapter_turns()
                };
                pagination::turn_label(book, turns)
            } else {
                self.chapter_info()
                    .1
                    .map(|r| format!("{r:.1} ➤"))
                    .unwrap_or_default()
            };
            let plan = font.plan(&label, Some(label_width + margin), None);
            x += bar_width + gap;
            font.render(fb, BLACK, &plan, pt!(x, y));
            *self.dirty_clock.borrow_mut() = false;
        }
    }

    fn render_rect(&self, rect: &Rectangle) -> Rectangle {
        rect.intersection(&self.rect).unwrap_or(self.rect)
    }

    fn resize(&mut self, rect: Rectangle, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        self.toggle_bars(Some(false), hub, rq, context);
        self.toggle_layout_panel(false, hub, rq, context);

        let old_rect = self.rect;
        self.rect = rect;

        {
            let font_size = context.settings.reader.font_size;
            let mut doc = self.doc.locked();
            doc.layout(rect.width(), rect.height(), font_size, CURRENT_DEVICE.dpi);
            let start = self.current_page;
            let (page, anchor) =
                relayout_position(&mut **doc, start, self.pages_count, self.relayout_anchor);
            eprintln!(
                "Reader resize {:?} -> {:?}: page {} anchor {:?} -> page {}",
                old_rect, rect, start, anchor, page
            );
            self.current_page = page;
            self.relayout_anchor = anchor;
            self.pages_count = doc.pages_count();
            self.text.clear();
        }

        // Otherwise a box laid out in landscape would leave its buttons off a portrait screen.
        if let Some(index) = locate_by_id(self, ViewId::PositionDialog) {
            self.children[index].resize(rect, hub, rq, context);
        }
        if let Some(index) = locate::<FrontlightWindow>(self) {
            self.children[index].resize(rect, hub, rq, context);
        }

        self.cache.clear();
        self.update(Some(UpdateMode::Full), hub, rq, context);
    }

    fn might_rotate(&self) -> bool {
        self.search.is_none() && locate_by_id(self, ViewId::FootnotePopup).is_none()
    }

    fn is_background(&self) -> bool {
        true
    }

    fn rect(&self) -> &Rectangle {
        &self.rect
    }

    fn rect_mut(&mut self) -> &mut Rectangle {
        &mut self.rect
    }

    fn children(&self) -> &Vec<Box<dyn View>> {
        &self.children
    }

    fn children_mut(&mut self) -> &mut Vec<Box<dyn View>> {
        &mut self.children
    }

    fn id(&self) -> Id {
        self.id
    }
}

#[cfg(test)]
mod tests {
    use super::layout_setting::Stepper;
    use super::*;
    use crate::helpers::load_json;
    use crate::reader_hub::test_support::TempDir;
    use crate::view::intermission::tests::context;
    use crate::view::keyboard::Keyboard;
    use crate::view::AppCmd;
    use std::sync::mpsc;

    #[test]
    fn a_value_input_closed_before_its_events_are_handled_leaves_nothing_behind() {
        let library = TempDir::new("layout-value-queued");
        let mut context = context(&library);
        let layout = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../keyboard-layouts/english.json"
        );
        context
            .keyboard_layouts
            .insert("English".to_string(), load_json(layout).unwrap());
        let (hub, events) = mpsc::channel();
        let mut rq = RenderQueue::new();
        let rect = context.fb.rect();
        let mut reader = Reader::from_html(rect, "", None, &hub, &mut context);
        // Taps queued behind a slow layout: the input is gone before the hub is read.
        for reopened in [None, Some(Stepper::LineHeight)] {
            reader.open_layout_value(Stepper::FontSize, &hub, &mut rq, &mut context);
            reader.close_layout_value(&mut rq, &mut context);
            if let Some(stepper) = reopened {
                reader.open_layout_value(stepper, &hub, &mut rq, &mut context);
            }
            let focus = reopened.map(ViewId::LayoutValueInput);
            assert_eq!(reader.focus, focus);
            for event in events.try_iter() {
                crate::view::handle_event(
                    &mut reader,
                    &event,
                    &hub,
                    &mut Bus::new(),
                    &mut rq,
                    &mut context,
                );
                assert_eq!(reader.focus, focus, "after {event:?}");
            }
            assert_eq!(locate::<Keyboard>(&reader).is_some(), reopened.is_some());
        }
    }

    /// A rotation lays the book out anew while the selection menu is open: the words selected
    /// may no longer be on the page.
    #[test]
    fn a_selection_whose_words_are_off_the_page_is_still_annotated() {
        let library = TempDir::new("selection-off-page");
        let mut context = context(&library);
        let (hub, _events) = mpsc::channel();
        let mut rq = RenderQueue::new();
        let rect = context.fb.rect();
        let mut reader = Reader::from_html(rect, "", None, &hub, &mut context);
        reader.info.reader = Some(Default::default());
        let select = |reader: &mut Reader| {
            reader.selection = Some(Selection {
                start: TextLocation::Dynamic(10),
                end: TextLocation::Dynamic(20),
                anchor: TextLocation::Dynamic(10),
            });
        };
        select(&mut reader);
        crate::view::handle_event(
            &mut reader,
            &Event::Select(EntryId::HighlightSelection),
            &hub,
            &mut Bus::new(),
            &mut rq,
            &mut context,
        );
        select(&mut reader);
        reader.save_note("kept", &hub, &mut rq, &mut context);
        let annotations = &reader.info.reader.as_ref().unwrap().annotations;
        let notes: Vec<_> = annotations.iter().map(|a| a.note.as_str()).collect();
        assert_eq!(notes, ["", "kept"]);
    }

    #[test]
    fn a_highlight_is_looked_up_by_its_first_words() {
        let library = TempDir::new("define-highlight");
        let mut context = context(&library);
        let (hub, events) = mpsc::channel();
        let mut rq = RenderQueue::new();
        let rect = context.fb.rect();
        let mut reader = Reader::from_html(rect, "", None, &hub, &mut context);
        let highlight = Annotation {
            text: "« one two three four five six".to_string(),
            ..Default::default()
        };
        let sel = highlight.selection;
        reader.info.reader = Some(ReaderInfo {
            annotations: vec![highlight],
            ..Default::default()
        });
        crate::view::handle_event(
            &mut reader,
            &Event::Select(EntryId::DefineAnnotation(sel)),
            &hub,
            &mut Bus::new(),
            &mut rq,
            &mut context,
        );
        let query = events.try_iter().find_map(|event| match event {
            Event::Select(EntryId::Launch(AppCmd::Dictionary { query, .. })) => Some(query),
            _ => None,
        });
        assert_eq!(query.as_deref(), Some("one two three four"));
        assert_eq!(reader.info.reader.unwrap().annotations.len(), 1);
    }

    #[test]
    fn a_very_long_hold_on_a_highlight_looks_up_the_word_under_the_finger() {
        let library = TempDir::new("define-held-highlight");
        let mut context = context(&library);
        let (hub, events) = mpsc::channel();
        let mut rq = RenderQueue::new();
        let rect = context.fb.rect();
        let html = "<html><body><p>one two three four five six seven</p></body></html>";
        let mut reader = Reader::from_html(rect, "", None, &hub, &mut context);
        let mut doc = HtmlDocument::new_from_memory(html);
        doc.load_test_fonts();
        doc.layout(600, 800, 10.0, 300);
        reader.doc = Arc::new(Mutex::new(Box::new(doc)));
        reader.update(None, &hub, &mut rq, &mut context);
        let chunk = &reader.chunks[0];
        let words = reader.text[&chunk.location].clone();
        let center = (words[5].rect * chunk.scale).to_rect() - chunk.frame.min + chunk.position;
        let center = center.center();
        reader.info.reader = Some(ReaderInfo {
            annotations: vec![Annotation {
                selection: [words[0].location, words[words.len() - 1].location],
                text: "one two three four five six seven".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        });
        reader.update_annotations();
        for gesture in [
            GestureEvent::HoldFingerShort(center, 0),
            GestureEvent::HoldFingerLong(center, 0),
        ] {
            crate::view::handle_event(
                &mut reader,
                &Event::Gesture(gesture),
                &hub,
                &mut Bus::new(),
                &mut rq,
                &mut context,
            );
        }
        let query = events.try_iter().find_map(|event| match event {
            Event::Select(EntryId::Launch(AppCmd::Dictionary { query, .. })) => Some(query),
            _ => None,
        });
        assert_eq!(query.as_deref(), Some("six"));
    }

    #[test]
    fn a_selection_running_over_several_pages_reads_in_the_order_of_the_book() {
        let library = TempDir::new("excerpt-order");
        let mut context = context(&library);
        let (hub, _events) = mpsc::channel();
        let rect = context.fb.rect();
        let mut reader = Reader::from_html(rect, "", None, &hub, &mut context);
        // Enough pages for the map not to happen to give them back in order.
        for page in 0..20 {
            reader.text.insert(
                page * 100,
                vec![BoundedText {
                    text: page.to_string(),
                    rect: rect!(0, 0, 1, 1).into(),
                    location: TextLocation::Dynamic(page * 100),
                }],
            );
        }
        let sel = [TextLocation::Dynamic(0), TextLocation::Dynamic(1900)];
        let expected: Vec<String> = (0..20).map(|page| page.to_string()).collect();
        assert_eq!(reader.text_excerpt(sel), Some(expected.join(" ")));
    }

    #[test]
    fn closing_the_value_input_frees_the_page_without_waiting_for_an_event() {
        let library = TempDir::new("layout-value");
        let mut context = context(&library);
        let layout = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../keyboard-layouts/english.json"
        );
        context
            .keyboard_layouts
            .insert("English".to_string(), load_json(layout).unwrap());
        let (hub, events) = mpsc::channel();
        let mut rq = RenderQueue::new();
        let rect = context.fb.rect();
        // Empty: laying out text takes fonts the test directory does not have.
        let mut reader = Reader::from_html(rect, "", None, &hub, &mut context);
        reader.open_layout_value(Stepper::FontSize, &hub, &mut rq, &mut context);
        for event in events.try_iter() {
            crate::view::handle_event(
                &mut reader,
                &event,
                &hub,
                &mut Bus::new(),
                &mut rq,
                &mut context,
            );
        }
        assert_eq!(
            reader.focus,
            Some(ViewId::LayoutValueInput(Stepper::FontSize))
        );
        // Going to sleep: what is then sent to the hub is taken by the sleep screen.
        reader.close_layout_value(&mut rq, &mut context);
        assert_eq!(reader.focus, None);
    }
}
