use super::bottom_bar::BottomBar;
use super::{chapter_counter, pagination, Chapter, Reader};
use crate::clock;
use crate::color::{BLACK, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::Location;
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::CycleDir;
use crate::geom::Point;
use crate::unit::{mm_to_px, scale_by_dpi};
use crate::view::common::locate;
use crate::view::intermission::Intermission;
use crate::view::notification::Notification;
use crate::view::ID_FEEDER;
use crate::view::SMALL_BAR_HEIGHT;
use crate::view::{Event, Hub, RenderData, RenderQueue};
use std::cell::Ref;

impl Reader {
    pub(super) fn chapter(&self) -> Ref<'_, Chapter> {
        {
            let mut ch = self.chapter.borrow_mut();
            if self.current_page != ch.page {
                ch.page = self.current_page;
                let mut doc = self.doc.lock().unwrap();
                let rtoc = self.toc().or_else(|| doc.toc());
                let chapter = rtoc
                    .as_ref()
                    .and_then(|toc| doc.chapter(self.current_page, toc));
                ch.title = chapter.map(|(c, _, _)| c.title.clone()).unwrap_or_default();
                ch.progress = chapter.map(|(_, p, _)| p).unwrap_or_default();
                ch.remain = chapter.map(|(_, _, r)| r).unwrap_or_default();
                ch.toc = rtoc;
            }
        }
        self.chapter.borrow()
    }

    pub(super) fn current_chapter_turns(&self) -> Option<usize> {
        self.book_turns.chapter_turns().or_else(|| {
            self.chapter_counts
                .get(&self.current_page)
                .copied()
                .flatten()
        })
    }

    pub(super) fn chapter_info(&self) -> (String, Option<f32>) {
        let chapter = self.chapter();
        let title = chapter.title.clone();
        if self.info.file.kind == "epub" {
            // Rendering only reads published counts; it never waits for the worker.
            let remain = self.current_chapter_turns().map(|turns| turns as f32);
            (title, remain)
        } else {
            (
                title,
                Some(if self.synthetic {
                    chapter.remain * self.font_size / 6.0
                } else {
                    chapter.remain
                }),
            )
        }
    }

    pub(super) fn refresh_chapter_label(&mut self, rq: &mut RenderQueue) {
        if let Some(index) = locate::<BottomBar>(self) {
            let (title, remain) = self.chapter_info();
            let bottom_bar = self.children[index]
                .as_mut()
                .downcast_mut::<BottomBar>()
                .unwrap();
            bottom_bar.update_chapter_label(title, remain, rq);
        }
    }

    pub(super) fn load_page_index(&mut self) {
        let index = {
            // Resolving the current chapter takes the document lock itself.
            let chapter = self.chapter();
            self.doc
                .lock()
                .unwrap()
                .cached_page_index(chapter.toc.as_deref().unwrap_or_default())
        };
        if let Some(index) = index {
            self.book_turns.set_index(&index);
        }
    }

    pub(super) fn prepare_chapter_count(&mut self, hub: &Hub, context: &Context) {
        if self.info.file.kind != "epub" {
            return;
        }
        let defaults = &context.settings.reader;
        let layout = chapter_counter::Layout {
            path: context.library.home.join(&self.info.file.path),
            cache_root: context.library.home.clone(),
            dims: (self.rect.width(), self.rect.height()),
            dpi: CURRENT_DEVICE.dpi,
            font_size: defaults.font_size,
            font_family: defaults.font_family.clone(),
            font_path: defaults.font_path.clone(),
            margin_width: defaults.margin_width,
            margin_applied: self.margin_applied,
            progress_bar: self.synthetic && self.progress_bar.enabled,
            line_height: defaults.line_height,
            text_align: defaults.text_align,
            hyphen_penalty: defaults.paragraph_breaker.hyphen_penalty,
            stretch_tolerance: defaults.paragraph_breaker.stretch_tolerance,
            ignore_document_css: defaults.ignore_document_css,
        };
        if self.chapter_count_layout.as_ref() != Some(&layout) {
            self.pagination = None;
            self.book_turns = pagination::BookTurns::default();
            *self.chapter.borrow_mut() = Chapter::default();
            self.doc
                .lock()
                .unwrap()
                .record_layout_use(self.chapter_count_layout.is_none());
            self.load_page_index();
            self.chapter_count_layout = Some(layout);
            self.chapter_counts.clear();
            self.chapter_count_page = None;
            self.chapter_count_generation = ID_FEEDER.next();
            if let Some(worker) = &self.chapter_count_worker {
                worker.invalidate();
            }
        }
        self.book_turns.position = self
            .doc
            .lock()
            .unwrap()
            .rendered_position(self.current_page);
        // Counts available from foreground layouts remain immediate. Zero extra
        // files guarantees this cannot paginate a continuation or boundary file.
        let (turns, pending) = if self.book_turns.chapter_turns().is_some() {
            (None, 0)
        } else {
            let chapter = self.chapter();
            let mut doc = self.doc.lock().unwrap();
            let turns = chapter
                .toc
                .as_ref()
                .and_then(|toc| doc.chapter_turns(self.current_page, toc, 0));
            let pending = if !defaults.idle_pagination
                && turns.is_none()
                && self.chapter_endpoint_lookahead_files > 0
            {
                chapter.toc.as_ref().map_or(0, |toc| {
                    doc.pending_layout_bytes(
                        Location::Exact(self.current_page),
                        toc,
                        self.chapter_endpoint_lookahead_files,
                    )
                })
            } else {
                0
            };
            (turns, pending)
        };
        if let Some(turns) = turns {
            self.chapter_counts.insert(self.current_page, Some(turns));
        }
        if self.chapter_count_page != Some(self.current_page) {
            self.chapter_count_generation = ID_FEEDER.next();
            self.chapter_count_page = Some(self.current_page);
            if let Some(worker) = &self.chapter_count_worker {
                worker.invalidate();
            }
            let needs_lookahead =
                pending > 0 && !self.chapter_counts.contains_key(&self.current_page);
            if let Some(pass) = &self.pagination {
                pass.prioritize(self.pagination_focus());
            } else if needs_lookahead
                || (defaults.idle_pagination && !self.book_turns.has_chapter_index())
            {
                // This queued event is handled only after this update's render
                // queue has been processed and its page submitted to the panel.
                hub.send(Event::StartPagination(
                    self.id,
                    self.chapter_count_generation,
                    self.current_page,
                ))
                .ok();
            }
        }
    }

    pub(super) fn start_pagination(&mut self, hub: &Hub, context: &Context) {
        let Some(layout) = self.chapter_count_layout.clone() else {
            return;
        };
        // The sleep screen is still redrawn, by the clock or a sync: `WakeUp` asks again.
        if locate::<Intermission>(self).is_some() {
            self.chapter_count_page = None;
            return;
        }
        let whole_book = context.settings.reader.idle_pagination;
        // Recheck after page submission. A completed index needs no file
        // scan, and navigation repairs individual display lists on demand.
        if whole_book {
            if self.pagination.is_some() || self.book_turns.has_chapter_index() {
                return;
            }
        } else if self.chapter_counts.contains_key(&self.current_page) {
            return;
        }
        let toc = self.chapter().toc.clone().unwrap_or_default();
        if whole_book {
            self.pagination = Some(pagination::Pass::start(
                self.id,
                hub.clone(),
                layout,
                self.pagination_focus(),
                toc,
            ));
        } else {
            let worker = self
                .chapter_count_worker
                .get_or_insert_with(|| chapter_counter::Worker::new(self.id, hub.clone()));
            worker.request(chapter_counter::Request {
                generation: self.chapter_count_generation,
                page: self.current_page,
                layout,
                toc,
                extra_files: self.chapter_endpoint_lookahead_files,
            });
        }
    }

    pub(super) fn pagination_focus(&self) -> pagination::Focus {
        pagination::Focus {
            generation: self.chapter_count_generation,
            page: self.current_page,
            position: self.book_turns.position,
            needs_count: self.current_chapter_turns().is_none(),
        }
    }

    pub(super) fn carry_chapter_count(&mut self, from: usize, to: usize, dir: CycleDir) {
        if self.info.file.kind != "epub"
            || from == to
            || self.book_turns.chapter_turns().is_some()
            || self.chapter_counts.contains_key(&to)
        {
            return;
        }
        let Some(Some(turns)) = self.chapter_counts.get(&from).copied() else {
            return;
        };
        let toc = self.chapter().toc.clone().unwrap_or_default();
        if toc.is_empty() {
            return;
        }
        let mut doc = self.doc.lock().unwrap();
        let adjacent = match dir {
            CycleDir::Next => doc.resolve_location(Location::Next(from)) == Some(to),
            CycleDir::Previous => doc.resolve_location(Location::Previous(from)) == Some(to),
        };
        if !adjacent {
            return;
        }
        let from_chapter = doc.chapter(from, &toc).map(|(chapter, _, _)| chapter.index);
        let to_chapter = doc.chapter(to, &toc).map(|(chapter, _, _)| chapter.index);
        if from_chapter.is_some() && from_chapter == to_chapter {
            let next = match dir {
                CycleDir::Next => turns.checked_sub(1),
                CycleDir::Previous => turns.checked_add(1),
            };
            if let Some(next) = next {
                self.chapter_counts.insert(to, Some(next));
            }
        }
    }

    pub(super) fn interrupt_chapter_count(&mut self) {
        if let Some(worker) = &self.chapter_count_worker {
            worker.invalidate();
            self.chapter_count_page = None;
        }
    }

    // A failed jump or a turn at the book boundary may not call update().
    pub(super) fn resume_chapter_count(&mut self, hub: &Hub, context: &Context) {
        if self.chapter_count_worker.is_some() && self.chapter_count_page.is_none() {
            self.prepare_chapter_count(hub, context);
        }
    }

    pub(super) fn has_progress_bar(&self) -> bool {
        self.synthetic && self.progress_bar.enabled && locate::<BottomBar>(self).is_none()
    }

    pub(super) fn refresh_footer(&self, rq: &mut RenderQueue) {
        let height = scale_by_dpi(
            SMALL_BAR_HEIGHT + self.progress_bar.vert_margin as f32,
            CURRENT_DEVICE.dpi,
        ) as i32;
        let footer = rect![
            self.rect.min.x,
            self.rect.max.y - height,
            self.rect.max.x,
            self.rect.max.y
        ];
        rq.add(RenderData::new(self.id, footer, UpdateMode::Gui));
    }

    pub(super) fn on_turn_label(&self, point: Point, fonts: &mut Fonts) -> bool {
        if !self.has_progress_bar() || self.info.file.kind != "epub" || self.focus.is_some() {
            return false;
        }
        // A banner hides the label: the tap goes through it, to the page.
        if self
            .children
            .iter()
            .any(|child| child.is::<Notification>() && child.rect().includes(point))
        {
            return false;
        }
        let dpi = CURRENT_DEVICE.dpi;
        let margin = scale_by_dpi(self.progress_bar.vert_margin as f32, dpi) as i32;
        if point.y < self.rect.max.y - margin - mm_to_px(4.0, dpi).round() as i32 {
            return false;
        }
        let font = font_from_style(fonts, &NORMAL_STYLE, dpi);
        let width = font.x_heights.0 as i32 * 7
            + scale_by_dpi(self.progress_bar.horz_margin as f32 + 10.0, dpi) as i32;
        point.x >= self.rect.max.x - width
    }

    pub(super) fn update_clock(&self, fb: &mut dyn Framebuffer, fonts: &mut Fonts) -> i32 {
        let pb = &self.progress_bar;
        let dpi = CURRENT_DEVICE.dpi;
        let font = font_from_style(fonts, &NORMAL_STYLE, dpi);
        let margin = scale_by_dpi(pb.horz_margin as f32, dpi) as i32;
        let y_margin = scale_by_dpi(pb.vert_margin as f32, dpi) as i32;
        let x = self.rect.min.x as i32 + margin;
        let y = self.rect.max.y as i32 - y_margin;
        let clock_width = font.x_heights.0 as i32 * self.time_format.chars().count() as i32;
        let time = clock::now();
        let plan = font.plan(
            clock::format(&time, &self.time_format),
            Some(clock_width + margin),
            None,
        );
        let rect = rect![
            pt!(self.rect.min.x, y - font.x_heights.1 as i32 - 1),
            pt!(x + clock_width, self.rect.max.y)
        ];
        fb.draw_rectangle(&rect, WHITE);
        font.render(fb, BLACK, &plan, pt!(x + clock_width - plan.width, y));
        *self.dirty_clock.borrow_mut() = false;
        clock_width
    }
}
