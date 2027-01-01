use super::results_bar::ResultsBar;
use super::search_results::Hit;
use super::sync_line::SyncLine;
use super::{Reader, Search, State, MAX_SEARCH_RESULTS};
use crate::color::BLACK;
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::{open, Document, Location, TextLocation};
use crate::framebuffer::UpdateMode;
use crate::geom::Rectangle;
use crate::geom::{halves, CycleDir, LinearDir};
use crate::helpers::MutexExt;
use crate::settings::DEFAULT_FONT_FAMILY;
use crate::unit::scale_by_dpi;
use crate::view::common::{locate, locate_by_id};
use crate::view::filler::Filler;
use crate::view::menu::{Menu, MenuKind};
use crate::view::search_bar::SearchBar;
use crate::view::top_bar::TopBar;
use crate::view::{EntryId, EntryKind, ViewId};
use crate::view::{Event, Hub, RenderData, RenderQueue, View};
use crate::view::{SMALL_BAR_HEIGHT, THICKNESS_MEDIUM};
use regex::Regex;
use std::collections::BTreeMap;
use std::mem::drop;
use std::sync::atomic::Ordering as AtomicOrdering;
use std::sync::{Arc, Mutex};
use std::thread;

impl Reader {
    pub(super) fn go_to_results_page(
        &mut self,
        index: usize,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let mut loc = None;
        if let Some(ref mut s) = self.search {
            if index < s.highlights.len() {
                s.current_page = index;
                loc = Some(
                    *s.highlights
                        .keys()
                        .nth(index)
                        .expect("the index is below the number of pages"),
                );
            }
        }
        if let Some(location) = loc {
            self.current_page = location;
            self.relayout_anchor = None;
            self.selection = None;
            self.state = State::Idle;
            self.update_results_bar(rq);
            self.update_bottom_bar(rq);
            self.update(None, hub, rq, context);
        }
    }

    pub(super) fn go_to_results_neighbor(
        &mut self,
        dir: CycleDir,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let loc = self.search.as_ref().and_then(|s| match dir {
            CycleDir::Next => s
                .highlights
                .range(self.current_page + 1..)
                .next()
                .map(|e| *e.0),
            CycleDir::Previous => s
                .highlights
                .range(..self.current_page)
                .next_back()
                .map(|e| *e.0),
        });
        if let Some(location) = loc {
            if let Some(ref mut s) = self.search {
                s.current_page = s.highlights.range(..=location).count().saturating_sub(1);
            }
            self.current_page = location;
            self.relayout_anchor = None;
            self.update_results_bar(rq);
            self.update_bottom_bar(rq);
            self.update(None, hub, rq, context);
        } else if let Some(ref s) = self.search {
            let msg = if s.running.load(AtomicOrdering::Relaxed) {
                "Recherche en cours…".to_string()
            } else {
                format!(
                    "{} page de résultats",
                    if dir == CycleDir::Next {
                        "Dernière"
                    } else {
                        "Première"
                    }
                )
            };
            hub.send(Event::Notify(msg)).ok();
        }
    }

    pub(super) fn update_results_bar(&mut self, rq: &mut RenderQueue) {
        if self.search.is_none() {
            return;
        }
        let (count, current_page, pages_count, completed) = {
            let s = self.search.as_ref().expect("the search was checked above");
            (
                s.results_count,
                s.current_page,
                s.highlights.len(),
                !s.running.load(AtomicOrdering::Relaxed),
            )
        };
        if let Some(index) = locate::<ResultsBar>(self) {
            let results_bar = self.child_mut(index).expect_mut::<ResultsBar>();
            results_bar.update_results_label(count, completed, rq);
            results_bar.update_page_label(current_page, pages_count, rq);
            results_bar.update_icons(current_page, pages_count, rq);
        }
    }

    pub(super) fn search(
        &mut self,
        text: &str,
        query: Regex,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &Context,
    ) {
        if let Some(ref old) = self.search {
            old.running.store(false, AtomicOrdering::Relaxed);
        }
        let s = Search {
            query: text.to_string(),
            ..Default::default()
        };

        // trigger draw stop button
        hub.send(Event::Update(UpdateMode::Gui)).ok();

        let hub2 = hub.clone();
        let path = context.library.home.join(&self.info.file.path);
        let settings = context.settings.clone();
        let dims = context.display.dims;
        let font_size = self.font_size;
        let show_progress = self.progress_bar.enabled;
        let doc2 = Arc::clone(&self.doc);
        let epub_layout = self.chapter_count_layout.clone();
        let running = Arc::clone(&s.running);
        let search_direction = self.search_direction;
        let pages_count = self.pages_count;
        let generation = s.generation;
        let delivery_ready = Arc::clone(&s.delivery_ready);
        let synthetic = self.synthetic;

        thread::spawn(move || {
            // File searches own their layout engine: scanning must never hold the
            // document mutex used by interactive navigation and page rendering.
            let cached = epub_layout.and_then(|layout| layout.open()).map(|mut doc| {
                doc.prepare_for_search();
                Arc::new(Mutex::new(Box::new(doc) as Box<dyn Document>))
            });
            let fast_scan = cached.is_some();
            #[cfg(target_os = "linux")]
            if fast_scan {
                unsafe {
                    libc::nice(10);
                }
            }
            let independent = cached.or_else(|| {
                open(&path).map(|mut doc| {
                    let defaults = &settings.reader;
                    doc.layout(dims.0, dims.1, font_size, CURRENT_DEVICE.dpi);
                    doc.set_margin_width(defaults.margin_width, synthetic && show_progress);
                    let family = &defaults.font_family;
                    if family != DEFAULT_FONT_FAMILY {
                        doc.set_font_family(family, &defaults.font_path);
                    }
                    doc.set_line_height(defaults.line_height);
                    doc.set_text_align(defaults.text_align);
                    doc.set_hyphen_penalty(defaults.paragraph_breaker.hyphen_penalty);
                    doc.set_stretch_tolerance(defaults.paragraph_breaker.stretch_tolerance);
                    doc.set_ignore_document_css(defaults.ignore_document_css);
                    Arc::new(Mutex::new(doc))
                })
            });
            let doc2 = independent.unwrap_or(doc2);
            let toc = doc2.locked().toc().unwrap_or_default();
            let mut results_count = 0;
            let mut loc = match search_direction {
                LinearDir::Forward => Location::Exact(0),
                LinearDir::Backward => Location::Exact(pages_count - 1),
            };

            loop {
                if !running.load(AtomicOrdering::Relaxed) {
                    break;
                }

                let mut doc = doc2.locked();
                let mut text = String::new();
                let mut rects = BTreeMap::new();

                if let Some(location) = doc.resolve_location(loc) {
                    if let Some((ref words, _)) = doc.words(Location::Exact(location)) {
                        if !words.is_empty() {
                            let mut end_offset = 0;
                            for word in words {
                                if !running.load(AtomicOrdering::Relaxed) {
                                    break;
                                }
                                let (is_dyn, offset) =
                                    if let TextLocation::Dynamic(offset) = word.location {
                                        (true, offset)
                                    } else {
                                        (false, 1)
                                    };
                                if text.ends_with('\u{00AD}') {
                                    text.pop();
                                } else if !text.ends_with('-')
                                    && !text.is_empty()
                                    && offset > end_offset
                                {
                                    text.push(' ');
                                }
                                rects.insert(text.len(), word.rect);
                                text += &word.text;
                                if is_dyn {
                                    end_offset = offset + word.text.len();
                                }
                            }
                        }
                        for m in query.find_iter(&text) {
                            if let Some((first, _)) = rects.range(..=m.start()).next_back() {
                                let mut match_rects = Vec::new();
                                for (_, rect) in rects.range(*first..m.end()) {
                                    if !running.load(AtomicOrdering::Relaxed) {
                                        break;
                                    }
                                    match_rects.push(*rect);
                                }
                                results_count += 1;
                                let chapter = doc
                                    .chapter(location, &toc)
                                    .map(|(c, _, _)| c.title.clone())
                                    .unwrap_or_else(|| "Livre".into());
                                let before: String = text[..m.start()]
                                    .chars()
                                    .rev()
                                    .take(55)
                                    .collect::<String>()
                                    .chars()
                                    .rev()
                                    .collect();
                                let after: String = text[m.end()..].chars().take(70).collect();
                                let position = if synthetic {
                                    format!(
                                        "ℓ {}",
                                        crate::view::page_label::location_label(location)
                                    )
                                } else {
                                    format!("p. {}", location + 1)
                                };
                                while !delivery_ready.load(AtomicOrdering::Acquire)
                                    && running.load(AtomicOrdering::Relaxed)
                                {
                                    thread::sleep(std::time::Duration::from_millis(10));
                                }
                                if !running.load(AtomicOrdering::Relaxed) {
                                    break;
                                }
                                delivery_ready.store(false, AtomicOrdering::Release);
                                if hub2
                                    .send(Event::SearchHit(
                                        generation,
                                        Hit {
                                            location,
                                            chapter,
                                            position,
                                            before,
                                            matched: m.as_str().to_string(),
                                            after,
                                        },
                                        match_rects,
                                    ))
                                    .is_err()
                                {
                                    break;
                                }
                                if results_count >= MAX_SEARCH_RESULTS
                                    && running.load(AtomicOrdering::Relaxed)
                                {
                                    hub2.send(Event::Notify(format!("Maximum de {MAX_SEARCH_RESULTS} résultats atteint. Recherche arrêtée."))).ok();
                                    running.store(false, AtomicOrdering::Relaxed);
                                    break;
                                }
                            }
                        }
                    }
                    loc = match search_direction {
                        LinearDir::Forward => Location::Next(location),
                        LinearDir::Backward => Location::Previous(location),
                    };
                } else {
                    break;
                }
                drop(doc);
                // An independent EPUB scan never competes for the reader's mutex.
                if !fast_scan {
                    thread::sleep(std::time::Duration::from_millis(15));
                }
            }

            running.store(false, AtomicOrdering::Relaxed);
            hub2.send(Event::SearchFinished(generation)).ok();
        });

        if self.search.is_some() {
            self.render_results(rq);
        }

        self.search = Some(s);
        hub.send(Event::ShowSearchResults).ok();
    }

    /// stop search or exit search mode if search already stopped or only 1 page of results
    pub(super) fn stop_search(&mut self, rq: &mut RenderQueue) {
        if let Some(ref mut s) = self.search {
            let was_running = s.running.swap(false, AtomicOrdering::Relaxed);
            let pages_count = s.highlights.len();
            self.render_results(rq);
            if !was_running || pages_count <= 1 {
                self.search = None;
            }
        }
    }

    pub(super) fn toggle_results_bar(
        &mut self,
        enable: bool,
        rq: &mut RenderQueue,
        _context: &mut Context,
    ) {
        if let Some(index) = locate::<ResultsBar>(self) {
            if enable {
                return;
            }

            let mut rect = *self.child(index).rect();
            rect.absorb(self.child(index - 1).rect());
            self.children.drain(index - 1..=index);
            rq.add(RenderData::expose(rect, UpdateMode::Gui));
        } else {
            if !enable {
                return;
            }

            let dpi = CURRENT_DEVICE.dpi;
            let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
            let small_height = scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32;
            let index = locate::<TopBar>(self).map(|index| index + 2).unwrap_or(0);

            let sp_rect = *self.child(index).rect() - pt!(0, small_height);
            let y_min = sp_rect.max.y;
            let mut rect = rect![
                self.rect.min.x,
                y_min,
                self.rect.max.x,
                y_min + small_height - thickness
            ];

            if let Some(ref s) = self.search {
                let results_bar = ResultsBar::new(
                    rect,
                    s.current_page,
                    s.highlights.len(),
                    s.results_count,
                    !s.running.load(AtomicOrdering::Relaxed),
                );
                self.children
                    .insert(index, Box::new(results_bar) as Box<dyn View>);
                let separator = Filler::new(sp_rect, BLACK);
                self.children
                    .insert(index, Box::new(separator) as Box<dyn View>);
                rect.absorb(&sp_rect);
                rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
            }
        }
    }

    pub(super) fn toggle_search_bar(
        &mut self,
        enable: bool,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate::<SearchBar>(self) {
            if enable {
                return;
            }

            if let Some(ViewId::ReaderSearchInput) = self.focus {
                self.toggle_keyboard(false, None, hub, rq, context);
            }

            if self.child(0).is::<TopBar>() {
                self.toggle_bars(Some(false), hub, rq, context);
            } else {
                let mut rect = *self.child(index).rect();
                rect.absorb(self.child(index - 1).rect());
                rect.absorb(self.child(index + 1).rect());
                self.children.drain(index - 1..=index + 1);
                rq.add(RenderData::expose(rect, UpdateMode::Gui));
            }
        } else {
            if !enable {
                return;
            }

            self.remove_scrubber(rq);
            // The search bar takes its place and that of its separator, to the pixel.
            if let Some(index) = locate::<SyncLine>(self) {
                self.children.drain(index - 1..=index);
            }

            let dpi = CURRENT_DEVICE.dpi;
            let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
            let (small_thickness, big_thickness) = halves(thickness);
            let small_height = scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32;
            let index = locate::<TopBar>(self).map(|index| index + 2).unwrap_or(0);

            if index == 0 {
                let sp_rect = rect![
                    self.rect.min.x,
                    self.rect.max.y - small_height - small_thickness,
                    self.rect.max.x,
                    self.rect.max.y - small_height + big_thickness
                ];
                let separator = Filler::new(sp_rect, BLACK);
                self.children
                    .insert(index, Box::new(separator) as Box<dyn View>);
            }

            let sp_rect = rect![
                self.rect.min.x,
                self.rect.max.y - 2 * small_height - small_thickness,
                self.rect.max.x,
                self.rect.max.y - 2 * small_height + big_thickness
            ];
            let y_min = sp_rect.max.y;
            let rect = rect![
                self.rect.min.x,
                y_min,
                self.rect.max.x,
                y_min + small_height - thickness
            ];
            let search_bar = SearchBar::new(rect, ViewId::ReaderSearchInput, "", "", true, context);
            self.children
                .insert(index, Box::new(search_bar) as Box<dyn View>);

            let separator = Filler::new(sp_rect, BLACK);
            self.children
                .insert(index, Box::new(separator) as Box<dyn View>);

            rq.add(RenderData::new(
                self.child(index).id(),
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            rq.add(RenderData::new(
                self.child(index + 1).id(),
                *self.child(index + 1).rect(),
                UpdateMode::Gui,
            ));

            if index == 0 {
                rq.add(RenderData::new(
                    self.child(index + 2).id(),
                    *self.child(index + 2).rect(),
                    UpdateMode::Gui,
                ));
            }

            self.toggle_keyboard(true, Some(ViewId::ReaderSearchInput), hub, rq, context);
            hub.send(Event::Focus(Some(ViewId::ReaderSearchInput))).ok();
        }
    }

    pub(super) fn toggle_search_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::SearchMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }

            let entries = vec![
                EntryKind::RadioButton(
                    "En avant".to_string(),
                    EntryId::SearchDirection(LinearDir::Forward),
                    self.search_direction == LinearDir::Forward,
                ),
                EntryKind::RadioButton(
                    "En arrière".to_string(),
                    EntryId::SearchDirection(LinearDir::Backward),
                    self.search_direction == LinearDir::Backward,
                ),
            ];

            let search_menu = Menu::new(
                rect,
                ViewId::SearchMenu,
                MenuKind::Contextual,
                entries,
                context,
            );
            rq.add(RenderData::new(
                search_menu.id(),
                *search_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children.push(Box::new(search_menu) as Box<dyn View>);
        }
    }

    pub(super) fn render_results(&self, rq: &mut RenderQueue) {
        for chunk in &self.chunks {
            if let Some(groups) = self
                .search
                .as_ref()
                .and_then(|s| s.highlights.get(&chunk.location))
            {
                for rects in groups {
                    let mut rect_opt: Option<Rectangle> = None;
                    for rect in rects {
                        let rect =
                            (*rect * chunk.scale).to_rect() - chunk.frame.min + chunk.position;
                        if let Some(ref mut r) = rect_opt {
                            r.absorb(&rect);
                        } else {
                            rect_opt = Some(rect);
                        }
                    }
                    if let Some(rect) = rect_opt {
                        rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
                    }
                }
            }
        }
    }
}
