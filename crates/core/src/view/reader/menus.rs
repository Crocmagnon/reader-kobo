use super::bottom_bar::BottomBar;
use super::results_bar::ResultsBar;
use super::scrubber::Scrubber;
use super::sync_line::SyncLine;
use super::toc_view::{Numbers, TocView};
use super::{sync_line, Reader};
use crate::color::BLACK;
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::BYTES_PER_PAGE;
use crate::document::{Location, Neighbors};
use crate::document::{SimpleTocEntry, TocEntry, TocLocation};
use crate::framebuffer::UpdateMode;
use crate::geom::halves;
use crate::geom::Rectangle;
use crate::helpers::AsciiExtension;
use crate::reader_hub;
use crate::unit::scale_by_dpi;
use crate::view::common::{locate, locate_by_id, rlocate};
use crate::view::filler::Filler;
use crate::view::keyboard::Keyboard;
use crate::view::menu::{Menu, MenuKind};
use crate::view::named_input::NamedInput;
use crate::view::search_bar::SearchBar;
use crate::view::top_bar::TopBar;
use crate::view::{EntryId, EntryKind, ViewId};
use crate::view::{Event, Hub, RenderData, RenderQueue, View};
use crate::view::{BIG_BAR_HEIGHT, SMALL_BAR_HEIGHT, THICKNESS_MEDIUM};
use rand_core::RngCore;
use regex::Regex;
use septem::prelude::*;
use septem::Roman;
use std::mem::drop;
use std::sync::atomic::Ordering as AtomicOrdering;
use std::sync::Arc;

impl Reader {
    pub(super) fn update_bottom_bar(&mut self, rq: &mut RenderQueue) {
        let current_page = self.current_page;
        if let Some(index) = locate::<BottomBar>(self) {
            let (title, remain) = self.chapter_info();
            let mut doc = self.doc.lock().unwrap();
            let bottom_bar = self.children[index]
                .as_mut()
                .downcast_mut::<BottomBar>()
                .unwrap();
            let neighbors = Neighbors {
                has_previous_page: doc.has_neighbor(Location::Previous(current_page)),
                has_next_page: doc.has_neighbor(Location::Next(current_page)),
            };
            bottom_bar.update_chapter_label(title, remain, rq);
            bottom_bar.update_page_label(current_page, self.pages_count, rq);
            bottom_bar.update_icons(&neighbors, rq);
        }
        self.set_scrubber(current_page, rq);
    }

    pub(super) fn set_scrubber(&mut self, loc: usize, rq: &mut RenderQueue) {
        if let Some(index) = locate::<Scrubber>(self) {
            let scrubber = self.children[index]
                .as_mut()
                .downcast_mut::<Scrubber>()
                .unwrap();
            scrubber.set_value(loc, rq);
        }
    }

    pub(super) fn toggle_keyboard(
        &mut self,
        enable: bool,
        id: Option<ViewId>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate::<Keyboard>(self) {
            if enable {
                return;
            }

            let mut rect = *self.child(index).rect();
            rect.absorb(self.child(index - 1).rect());

            if index == 1 {
                rect.absorb(self.child(index + 1).rect());
                self.children.drain(index - 1..=index + 1);
                rq.add(RenderData::expose(rect, UpdateMode::Gui));
            } else {
                self.children.drain(index - 1..=index);

                let start_index = locate::<TopBar>(self).map(|index| index + 2).unwrap_or(0);
                let y_min = self.child(start_index).rect().min.y;
                let delta_y = rect.height() as i32;

                for i in start_index..index - 1 {
                    let shifted_rect = *self.child(i).rect() + pt!(0, delta_y);
                    self.child_mut(i).resize(shifted_rect, hub, rq, context);
                    rq.add(RenderData::new(
                        self.child(i).id(),
                        shifted_rect,
                        UpdateMode::Gui,
                    ));
                }

                let rect = rect![self.rect.min.x, y_min, self.rect.max.x, y_min + delta_y];
                rq.add(RenderData::expose(rect, UpdateMode::Gui));
            }

            context.kb_rect = Rectangle::default();
            hub.send(Event::Focus(None)).ok();
        } else {
            if !enable {
                return;
            }

            let dpi = CURRENT_DEVICE.dpi;
            let (small_height, big_height) = (
                scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32,
                scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32,
            );
            let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
            let (small_thickness, big_thickness) = halves(thickness);

            let mut kb_rect = rect![
                self.rect.min.x,
                self.rect.max.y - (small_height + 3 * big_height) as i32 + big_thickness,
                self.rect.max.x,
                self.rect.max.y - small_height - small_thickness
            ];

            let number = matches!(
                id,
                Some(ViewId::GoToPageInput)
                    | Some(ViewId::GoToResultsPageInput)
                    | Some(ViewId::NamePageInput)
            );

            let index = rlocate::<Filler>(self).unwrap_or(0);

            if index == 0 {
                let separator = Filler::new(
                    rect![
                        self.rect.min.x,
                        kb_rect.max.y,
                        self.rect.max.x,
                        kb_rect.max.y + thickness
                    ],
                    BLACK,
                );
                self.children
                    .insert(index, Box::new(separator) as Box<dyn View>);
            }

            let keyboard = Keyboard::new(&mut kb_rect, number, context);
            self.children
                .insert(index, Box::new(keyboard) as Box<dyn View>);

            let separator = Filler::new(
                rect![
                    self.rect.min.x,
                    kb_rect.min.y - thickness,
                    self.rect.max.x,
                    kb_rect.min.y
                ],
                BLACK,
            );
            self.children
                .insert(index, Box::new(separator) as Box<dyn View>);

            if index == 0 {
                for i in index..index + 3 {
                    rq.add(RenderData::new(
                        self.child(i).id(),
                        *self.child(i).rect(),
                        UpdateMode::Gui,
                    ));
                }
            } else {
                for i in index..index + 2 {
                    rq.add(RenderData::new(
                        self.child(i).id(),
                        *self.child(i).rect(),
                        UpdateMode::Gui,
                    ));
                }

                let delta_y = kb_rect.height() as i32 + thickness;
                let start_index = locate::<TopBar>(self).map(|index| index + 2).unwrap_or(0);

                for i in start_index..index {
                    let shifted_rect = *self.child(i).rect() + pt!(0, -delta_y);
                    self.child_mut(i).resize(shifted_rect, hub, rq, context);
                    rq.add(RenderData::new(
                        self.child(i).id(),
                        shifted_rect,
                        UpdateMode::Gui,
                    ));
                }
            }
        }
    }

    pub(super) fn toggle_bars(
        &mut self,
        enable: Option<bool>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(top_index) = locate::<TopBar>(self).or_else(|| {
            if self.search.is_some() && locate::<BottomBar>(self).is_some() {
                Some(0)
            } else {
                None
            }
        }) {
            if let Some(true) = enable {
                return;
            }

            if let Some(bottom_index) = locate::<BottomBar>(self) {
                let mut top_rect = *self.child(top_index).rect();
                for i in top_index + 1..=bottom_index {
                    top_rect.absorb(self.child(i).rect());
                }

                // The sliders leave more than the bars do. Kept apart from the rest: updates that
                // overlap wait for each other.
                let sliders = self.children[top_index..=bottom_index]
                    .iter()
                    .filter(|child| child.is::<Scrubber>())
                    .map(|child| *child.rect())
                    .reduce(|mut all, rect| {
                        all.absorb(&rect);
                        all
                    });
                self.children.drain(top_index..=bottom_index);

                if let Some(sliders) = sliders {
                    rq.add(RenderData::uncover(sliders));
                    let (mut above, mut below) = (top_rect, top_rect);
                    above.max.y = sliders.min.y;
                    below.min.y = sliders.max.y;
                    rq.add(RenderData::expose(above, UpdateMode::Gui));
                    rq.add(RenderData::expose(below, UpdateMode::Gui));
                } else {
                    rq.add(RenderData::expose(top_rect, UpdateMode::Gui));
                }
                hub.send(Event::Focus(None)).ok();
            }
        } else {
            if let Some(false) = enable {
                return;
            }

            let dpi = CURRENT_DEVICE.dpi;
            let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
            let (small_thickness, big_thickness) = halves(thickness);
            let small_height = scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32;

            let mut doc = self.doc.lock().unwrap();
            let mut index = 0;

            if self.search.is_none() {
                let top_bar = TopBar::new(
                    rect![
                        self.rect.min.x,
                        self.rect.min.y,
                        self.rect.max.x,
                        self.rect.min.y + small_height - small_thickness
                    ],
                    Event::Back,
                    self.info.title(),
                    context,
                );

                self.children
                    .insert(index, Box::new(top_bar) as Box<dyn View>);
                index += 1;

                let separator = Filler::new(
                    rect![
                        self.rect.min.x,
                        self.rect.min.y + small_height - small_thickness,
                        self.rect.max.x,
                        self.rect.min.y + small_height + big_thickness
                    ],
                    BLACK,
                );
                self.children
                    .insert(index, Box::new(separator) as Box<dyn View>);
                index += 1;
            }

            if let Some(ref s) = self.search {
                if let Some(sindex) = rlocate::<SearchBar>(self) {
                    index = sindex + 2;
                } else {
                    let separator = Filler::new(
                        rect![
                            self.rect.min.x,
                            self.rect.max.y - 3 * small_height - small_thickness,
                            self.rect.max.x,
                            self.rect.max.y - 3 * small_height + big_thickness
                        ],
                        BLACK,
                    );
                    self.children
                        .insert(index, Box::new(separator) as Box<dyn View>);
                    index += 1;

                    let results_bar = ResultsBar::new(
                        rect![
                            self.rect.min.x,
                            self.rect.max.y - 3 * small_height + big_thickness,
                            self.rect.max.x,
                            self.rect.max.y - 2 * small_height - small_thickness
                        ],
                        s.current_page,
                        s.highlights.len(),
                        s.results_count,
                        !s.running.load(AtomicOrdering::Relaxed),
                    );
                    self.children
                        .insert(index, Box::new(results_bar) as Box<dyn View>);
                    index += 1;

                    let separator = Filler::new(
                        rect![
                            self.rect.min.x,
                            self.rect.max.y - 2 * small_height - small_thickness,
                            self.rect.max.x,
                            self.rect.max.y - 2 * small_height + big_thickness
                        ],
                        BLACK,
                    );
                    self.children
                        .insert(index, Box::new(separator) as Box<dyn View>);
                    index += 1;

                    let search_bar = SearchBar::new(
                        rect![
                            self.rect.min.x,
                            self.rect.max.y - 2 * small_height + big_thickness,
                            self.rect.max.x,
                            self.rect.max.y - small_height - small_thickness
                        ],
                        ViewId::ReaderSearchInput,
                        "",
                        &s.query,
                        true,
                        context,
                    );
                    self.children
                        .insert(index, Box::new(search_bar) as Box<dyn View>);
                    index += 1;
                }
            }

            let separator = Filler::new(
                rect![
                    self.rect.min.x,
                    self.rect.max.y - small_height - small_thickness,
                    self.rect.max.x,
                    self.rect.max.y - small_height + big_thickness
                ],
                BLACK,
            );
            self.children
                .insert(index, Box::new(separator) as Box<dyn View>);
            index += 1;

            if self.search.is_none() && !self.ephemeral && reader_hub::ui::book_open(context) {
                let y_min = self.rect.max.y - 2 * small_height;
                let line = SyncLine::new(
                    rect![
                        self.rect.min.x,
                        y_min + big_thickness,
                        self.rect.max.x,
                        self.rect.max.y - small_height - small_thickness
                    ],
                    sync_line::text(context),
                );
                let separator = Filler::new(
                    rect![
                        self.rect.min.x,
                        y_min - small_thickness,
                        self.rect.max.x,
                        y_min + big_thickness
                    ],
                    BLACK,
                );
                // Above the separator of the bottom bar.
                self.children
                    .insert(index - 1, Box::new(line) as Box<dyn View>);
                self.children
                    .insert(index - 1, Box::new(separator) as Box<dyn View>);
                index += 2;
            }

            let neighbors = Neighbors {
                has_previous_page: doc.has_neighbor(Location::Previous(self.current_page)),
                has_next_page: doc.has_neighbor(Location::Next(self.current_page)),
            };

            drop(doc);

            let bottom_bar = {
                let (title, remain) = self.chapter_info();
                let bar = BottomBar::new(
                    rect![
                        self.rect.min.x,
                        self.rect.max.y - small_height + big_thickness,
                        self.rect.max.x,
                        self.rect.max.y
                    ],
                    self.current_page,
                    self.pages_count,
                    title,
                    remain,
                    &neighbors,
                    self.synthetic,
                )
                .search_mode(self.search.is_some());
                bar.for_book(!self.ephemeral)
            };
            self.children
                .insert(index, Box::new(bottom_bar) as Box<dyn View>);

            for i in 0..=index {
                rq.add(RenderData::new(
                    self.child(i).id(),
                    *self.child(i).rect(),
                    UpdateMode::Gui,
                ));
            }
        }
    }

    /// Shows or hides the page slider above the bottom bar of a book, and above its sync line.
    pub(super) fn toggle_page_slider(&mut self, rq: &mut RenderQueue) {
        if locate::<Scrubber>(self).is_some() {
            self.remove_scrubber(rq);
            return;
        }

        let Some(bottom_index) = locate::<BottomBar>(self) else {
            return;
        };
        let dpi = CURRENT_DEVICE.dpi;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (small_thickness, big_thickness) = halves(thickness);
        let small_height = scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32;
        let height = (small_height + scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32) / 2;
        // Below the separator of what it opens above, so that closing the bars takes it along.
        let index = locate::<SyncLine>(self).unwrap_or(bottom_index) - 1;
        let y_max = self.child(index).rect().min.y;
        let y_min = y_max - height;

        let scrubber = Scrubber::new(
            rect![self.rect.min.x, y_min, self.rect.max.x, y_max],
            self.current_page,
            self.pages_count,
            self.synthetic,
            true,
        );
        let separator = Filler::new(
            rect![
                self.rect.min.x,
                y_min - small_thickness,
                self.rect.max.x,
                y_min + big_thickness
            ],
            BLACK,
        );
        self.children
            .insert(index, Box::new(separator) as Box<dyn View>);
        self.children
            .insert(index, Box::new(scrubber) as Box<dyn View>);
        for i in index..=index + 1 {
            rq.add(RenderData::new(
                self.child(i).id(),
                *self.child(i).rect(),
                UpdateMode::Gui,
            ));
        }
    }

    pub(super) fn toggle_name_page(
        &mut self,
        enable: Option<bool>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::NamePage) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);

            self.toggle_keyboard(false, None, hub, rq, context);
        } else {
            if let Some(false) = enable {
                return;
            }

            let name_page = NamedInput::new(
                "Nommer la page".to_string(),
                ViewId::NamePage,
                ViewId::NamePageInput,
                4,
                context,
            );
            rq.add(RenderData::new(
                name_page.id(),
                *name_page.rect(),
                UpdateMode::Gui,
            ));
            hub.send(Event::Focus(Some(ViewId::NamePageInput))).ok();

            self.children.push(Box::new(name_page) as Box<dyn View>);
        }
    }

    pub(super) fn remove_scrubber(&mut self, rq: &mut RenderQueue) {
        if let Some(index) = locate::<Scrubber>(self) {
            // The slider comes with its own separator.
            let mut rect = *self.child(index).rect();
            rect.absorb(self.child(index + 1).rect());
            self.children.drain(index..=index + 1);
            rq.add(RenderData::uncover(rect));
        }
    }

    pub(super) fn toggle_go_to_page(
        &mut self,
        enable: Option<bool>,
        id: ViewId,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let (text, input_id) = if id == ViewId::GoToPage {
            ("Aller à la page", ViewId::GoToPageInput)
        } else {
            ("Aller à la page de résultats", ViewId::GoToResultsPageInput)
        };

        if let Some(index) = locate_by_id(self, id) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
            self.toggle_keyboard(false, None, hub, rq, context);
            self.toggle_bars(Some(false), hub, rq, context);
        } else {
            if let Some(false) = enable {
                return;
            }

            self.remove_scrubber(rq);
            let go_to_page = NamedInput::new(text.to_string(), id, input_id, 4, context);
            rq.add(RenderData::new(
                go_to_page.id(),
                *go_to_page.rect(),
                UpdateMode::Gui,
            ));
            hub.send(Event::Focus(Some(input_id))).ok();

            self.children.push(Box::new(go_to_page) as Box<dyn View>);
        }
    }

    pub fn toggle_title_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::TitleMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }

            let mut entries = Vec::new();

            if self.ephemeral {
                entries.push(EntryKind::Command("Enregistrer".to_string(), EntryId::Save));
            }

            if self
                .info
                .reader
                .as_ref()
                .map_or(false, |r| !r.annotations.is_empty())
            {
                entries.push(EntryKind::Command(
                    "Annotations".to_string(),
                    EntryId::Annotations,
                ));
            }

            if self
                .info
                .reader
                .as_ref()
                .map_or(false, |r| !r.bookmarks.is_empty())
            {
                entries.push(EntryKind::Command(
                    "Marque-pages".to_string(),
                    EntryId::Bookmarks,
                ));
            }

            if !entries.is_empty() {
                entries.push(EntryKind::Separator);
            }

            entries.push(EntryKind::CheckBox(
                "Tramage".to_string(),
                EntryId::ToggleDithered,
                context.fb.dithered(),
            ));

            let kind = if let Some(_) = locate::<TopBar>(self) {
                MenuKind::DropDown
            } else {
                MenuKind::Contextual
            };

            let title_menu = Menu::new(rect, ViewId::TitleMenu, kind, entries, context);
            rq.add(RenderData::new(
                title_menu.id(),
                *title_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children.push(Box::new(title_menu) as Box<dyn View>);
        }
    }

    pub(super) fn toggle_page_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::PageMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }

            let has_name = self
                .info
                .reader
                .as_ref()
                .map_or(false, |r| r.page_names.contains_key(&self.current_page));

            let mut entries = vec![EntryKind::Command(
                "Nommer".to_string(),
                EntryId::SetPageName,
            )];
            if has_name {
                entries.push(EntryKind::Command(
                    "Retirer le nom".to_string(),
                    EntryId::RemovePageName,
                ));
            }
            let names = self
                .info
                .reader
                .as_ref()
                .map(|r| {
                    r.page_names
                        .iter()
                        .map(|(i, s)| EntryKind::Command(s.to_string(), EntryId::GoTo(*i)))
                        .collect::<Vec<EntryKind>>()
                })
                .unwrap_or_default();
            if !names.is_empty() {
                entries.push(EntryKind::Separator);
                entries.push(EntryKind::SubMenu("Aller à".to_string(), names));
            }

            let page_menu = Menu::new(rect, ViewId::PageMenu, MenuKind::DropDown, entries, context);
            rq.add(RenderData::new(
                page_menu.id(),
                *page_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children.push(Box::new(page_menu) as Box<dyn View>);
        }
    }

    pub(super) fn toc(&self) -> Option<Vec<TocEntry>> {
        let mut index = 0;
        self.info
            .toc
            .as_ref()
            .map(|simple_toc| self.toc_aux(simple_toc, &mut index))
    }

    pub(super) fn toc_view(&self) -> Option<TocView> {
        let toc = self
            .toc()
            .filter(|toc| !toc.is_empty())
            .or_else(|| self.doc.lock().unwrap().toc())
            .filter(|toc| !toc.is_empty())?;
        let current_index = self
            .doc
            .lock()
            .unwrap()
            .chapter(self.current_page, &toc)
            .map_or(usize::MAX, |(entry, _, _)| entry.index);
        let numbers = if self.synthetic {
            Numbers::Locations(Arc::downgrade(&self.doc))
        } else {
            Numbers::None
        };
        Some(TocView::new(self.rect, &toc, current_index, numbers))
    }

    pub fn open_toc_on_first_open(&mut self) {
        if let Some(view) = self.toc_view() {
            self.children.push(Box::new(view));
        }
    }

    pub(super) fn toc_aux(
        &self,
        simple_toc: &[SimpleTocEntry],
        index: &mut usize,
    ) -> Vec<TocEntry> {
        let mut toc = Vec::new();
        for entry in simple_toc {
            *index += 1;
            match entry {
                SimpleTocEntry::Leaf(title, location)
                | SimpleTocEntry::Container(title, location, _) => {
                    let current_title = title.clone();
                    let current_location = match location {
                        TocLocation::Uri(uri) if uri.starts_with('\'') => self
                            .find_page_by_name(&uri[1..])
                            .map(Location::Exact)
                            .unwrap_or_else(|| location.clone().into()),
                        _ => location.clone().into(),
                    };
                    let current_index = *index;
                    let current_children = if let SimpleTocEntry::Container(_, _, children) = entry
                    {
                        self.toc_aux(children, index)
                    } else {
                        Vec::new()
                    };
                    toc.push(TocEntry {
                        title: current_title,
                        location: current_location,
                        index: current_index,
                        children: current_children,
                    });
                }
            }
        }
        toc
    }

    pub(super) fn find_page_by_name(&self, name: &str) -> Option<usize> {
        self.info.reader.as_ref().and_then(|r| {
            if let Ok(a) = name.parse::<u32>() {
                r.page_names
                    .iter()
                    .filter_map(|(i, s)| s.parse::<u32>().ok().map(|b| (b, i)))
                    .filter(|(b, _)| *b <= a)
                    .max_by(|x, y| x.0.cmp(&y.0))
                    .map(|(b, i)| *i + (a - b) as usize)
            } else if let Some(a) = name.chars().next().and_then(|c| c.to_alphabetic_digit()) {
                r.page_names
                    .iter()
                    .filter_map(|(i, s)| {
                        s.chars()
                            .next()
                            .and_then(|c| c.to_alphabetic_digit())
                            .map(|c| (c, i))
                    })
                    .filter(|(b, _)| *b <= a)
                    .max_by(|x, y| x.0.cmp(&y.0))
                    .map(|(b, i)| *i + (a - b) as usize)
            } else if let Ok(a) = Roman::from_str(name) {
                r.page_names
                    .iter()
                    .filter_map(|(i, s)| Roman::from_str(s).ok().map(|b| (*b, i)))
                    .filter(|(b, _)| *b <= *a)
                    .max_by(|x, y| x.0.cmp(&y.0))
                    .map(|(b, i)| *i + (*a - b) as usize)
            } else {
                None
            }
        })
    }

    pub(super) fn go_to_typed_page(
        &mut self,
        text: &str,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        let re = Regex::new(r#"^([-+'])?(.+)$"#).unwrap();
        if let Some(caps) = re.captures(text) {
            let prefix = caps.get(1).map(|m| m.as_str());
            if prefix == Some("'") {
                if let Some(location) = self.find_page_by_name(&caps[2]) {
                    self.go_to_page(location, true, hub, rq, context);
                }
            } else {
                if text == "_" {
                    let location = (context.rng.next_u64() % self.pages_count as u64) as usize;
                    self.go_to_page(location, true, hub, rq, context);
                } else if text == "(" {
                    self.go_to_page(0, true, hub, rq, context);
                } else if text == ")" {
                    self.go_to_page(self.pages_count.saturating_sub(1), true, hub, rq, context);
                } else if let Some(percent) = text.strip_suffix('%') {
                    if let Ok(number) = percent.parse::<f64>() {
                        let location = (number.max(0.0).min(100.0) / 100.0
                            * self.pages_count as f64)
                            .round() as usize;
                        self.go_to_page(location, true, hub, rq, context);
                    }
                } else if let Ok(number) = caps[2].parse::<f64>() {
                    let location = {
                        let bpp = if self.synthetic { BYTES_PER_PAGE } else { 1.0 };
                        let mut index = (number * bpp).max(0.0).round() as usize;
                        match prefix {
                            Some("-") => index = self.current_page.saturating_sub(index),
                            Some("+") => index += self.current_page,
                            _ => index = index.saturating_sub(1 / (bpp as usize)),
                        }
                        index
                    };
                    self.go_to_page(location, true, hub, rq, context);
                }
            }
        }
        true
    }
}
