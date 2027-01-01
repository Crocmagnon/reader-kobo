mod book;
mod bottom_bar;
mod directories_bar;
mod directory;
mod library_label;
mod navigation_bar;
mod preview;
mod shelf;

use self::bottom_bar::BottomBar;
use self::navigation_bar::NavigationBar;
use self::shelf::Shelf;
use super::top_bar::TopBar;
use crate::color::BLACK;
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::{halves, CycleDir, DiagDir, Dir, Rectangle};
use crate::gesture::GestureEvent;
use crate::input::{ButtonCode, ButtonStatus, DeviceEvent};
use crate::library::Library;
use crate::metadata::{BookQuery, Info, Metadata, SimpleStatus, SortMethod};
use crate::reader_hub::ui as reader_hub;
use crate::settings::FirstColumn;
use crate::settings::LibraryView;
use crate::unit::scale_by_dpi;
use crate::view::common::{locate, locate_by_id, rlocate};
use crate::view::common::{
    toggle_battery_menu, toggle_clock_menu, toggle_main_menu, toggle_wifi_menu,
};
use crate::view::dialog::Dialog;
use crate::view::filler::Filler;
use crate::view::keyboard::Keyboard;
use crate::view::light_gesture::{
    adjust_light, band_width, edge_swipe, has_warmth, shelf_stroke, stroke_ends,
};
use crate::view::menu::{Menu, MenuKind};
use crate::view::menu_entry::MenuEntry;
use crate::view::named_input::NamedInput;
use crate::view::notification::Notification;
use crate::view::search_bar::SearchBar;
use crate::view::{Bus, Event, Hub, RenderData, RenderQueue, View};
use crate::view::{EntryId, EntryKind, Id, ViewId, ID_FEEDER};
use crate::view::{BIG_BAR_HEIGHT, SMALL_BAR_HEIGHT, THICKNESS_MEDIUM};
use anyhow::Error;
use rand_core::Rng;
use std::mem;
use std::path::{Path, PathBuf};
use unicode_normalization::char::is_combining_mark;

#[derive(Debug)]
pub struct Home {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    current_page: usize,
    pages_count: usize,
    shelf_index: usize,
    focus: Option<ViewId>,
    query: Option<BookQuery>,
    sort_method: SortMethod,
    reverse_order: bool,
    visible_books: Metadata,
    current_directory: PathBuf,
    target_document: Option<PathBuf>,
}

impl Home {
    /// The books listed in the current directory (read by the emulator's `state` command).
    pub fn visible_books(&self) -> &[Info] {
        &self.visible_books
    }

    pub fn new(
        rect: Rectangle,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> Result<Home, Error> {
        let id = ID_FEEDER.next();
        let dpi = CURRENT_DEVICE.dpi;
        let mut children = Vec::new();

        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (small_thickness, big_thickness) = halves(thickness);
        let (small_height, big_height) = (
            scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32,
            scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32,
        );

        let selected_library = context.settings.selected_library;
        let library_settings = &context.settings.libraries[selected_library];

        let sort_method = library_settings.sort_method;
        let reverse_order = sort_method.reverse_order();

        context.library.sort(sort_method, reverse_order);

        let current_directory = context.library.remembered_dir();
        let (visible_books, dirs) = context.library.list(&current_directory, None, false);
        let count = visible_books.len();
        let current_page = 0;
        let mut shelf_index = 2;

        let top_bar = TopBar::new(
            rect![
                rect.min.x,
                rect.min.y,
                rect.max.x,
                rect.min.y + small_height - small_thickness
            ],
            Event::Toggle(ViewId::SearchBar),
            sort_method.title(),
            context,
        );
        children.push(Box::new(top_bar) as Box<dyn View>);

        let separator = Filler::new(
            rect![
                rect.min.x,
                rect.min.y + small_height - small_thickness,
                rect.max.x,
                rect.min.y + small_height + big_thickness
            ],
            BLACK,
        );
        children.push(Box::new(separator) as Box<dyn View>);

        let mut y_start = rect.min.y + small_height + big_thickness;

        if context.settings.home.navigation_bar {
            let mut nav_bar = NavigationBar::new(
                rect![
                    rect.min.x,
                    y_start,
                    rect.max.x,
                    y_start + small_height - thickness
                ],
                rect.max.y - small_height - big_height - small_thickness,
                context.settings.home.max_levels,
            );

            nav_bar.set_path(&current_directory, &dirs, &mut RenderQueue::new(), context);
            y_start = nav_bar.rect().max.y;

            children.push(Box::new(nav_bar) as Box<dyn View>);

            let separator = Filler::new(
                rect![rect.min.x, y_start, rect.max.x, y_start + thickness],
                BLACK,
            );
            children.push(Box::new(separator) as Box<dyn View>);
            y_start += thickness;
            shelf_index += 2;
        }

        let selected_library = context.settings.selected_library;
        let library_settings = &context.settings.libraries[selected_library];

        let mut shelf = Shelf::new(
            rect![
                rect.min.x,
                y_start,
                rect.max.x,
                rect.max.y - small_height - small_thickness
            ],
            library_settings.first_column,
            library_settings.library_view,
        );

        let max_items = shelf.max_items();
        let pages_count = (visible_books.len() as f32 / max_items as f32).ceil() as usize;
        let index_lower = current_page * max_items;
        let index_upper = (index_lower + max_items).min(visible_books.len());

        shelf.update(
            &visible_books[index_lower..index_upper],
            empty_text(&context.library, &visible_books, &current_directory, false),
            hub,
            &mut RenderQueue::new(),
            context,
        );

        children.push(Box::new(shelf) as Box<dyn View>);

        let separator = Filler::new(
            rect![
                rect.min.x,
                rect.max.y - small_height - small_thickness,
                rect.max.x,
                rect.max.y - small_height + big_thickness
            ],
            BLACK,
        );
        children.push(Box::new(separator) as Box<dyn View>);

        let bottom_bar = BottomBar::new(
            rect![
                rect.min.x,
                rect.max.y - small_height + big_thickness,
                rect.max.x,
                rect.max.y
            ],
            current_page,
            pages_count,
            &library_settings.name,
            count,
            current_directory != context.library.home,
        );
        children.push(Box::new(bottom_bar) as Box<dyn View>);

        rq.add(RenderData::new(id, rect, UpdateMode::Full));

        Ok(Home {
            id,
            rect,
            children,
            current_page,
            pages_count,
            shelf_index,
            focus: None,
            query: None,
            sort_method,
            reverse_order,
            visible_books,
            current_directory,
            target_document: None,
        })
    }

    fn select_directory(
        &mut self,
        path: &Path,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if self.current_directory == path {
            return;
        }

        self.current_directory = path.to_path_buf();

        let (files, dirs) =
            context
                .library
                .list(&self.current_directory, self.query.as_ref(), false);
        self.visible_books = files;
        self.current_page = 0;

        let index = 2;

        if context.settings.home.navigation_bar {
            let nav_bar = self.children[index].as_mut().expect_mut::<NavigationBar>();
            nav_bar.set_path(&self.current_directory, &dirs, rq, context);
            self.adjust_shelf_top_edge();
            rq.add(RenderData::new(
                self.child(index + 1).id(),
                *self.child(index + 1).rect(),
                UpdateMode::Partial,
            ));
            rq.add(RenderData::new(
                self.child(index).id(),
                *self.child(index).rect(),
                UpdateMode::Partial,
            ));
        }

        self.update_shelf(true, hub, rq, context);
        self.update_bottom_bar(rq, context);
    }

    fn adjust_shelf_top_edge(&mut self) {
        let index = self.shelf_index - 2;
        let y_shift = self.children[index].rect().max.y - self.children[index + 1].rect().min.y;
        *self.children[index + 1].rect_mut() += pt!(0, y_shift);
        self.children[index + 2].rect_mut().min.y = self.children[index + 1].rect().max.y;
    }

    fn toggle_select_directory(
        &mut self,
        path: &Path,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if self.current_directory.starts_with(path) {
            if let Some(parent) = path.parent() {
                self.select_directory(parent, hub, rq, context);
            }
        } else {
            self.select_directory(path, hub, rq, context);
        }
    }

    fn go_to_page(&mut self, index: usize, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        if index >= self.pages_count {
            return;
        }
        self.current_page = index;
        self.update_shelf(false, hub, rq, context);
        self.update_bottom_bar(rq, context);
    }

    fn go_to_neighbor(
        &mut self,
        dir: CycleDir,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        // luu let wraparound
        match dir {
            CycleDir::Next => {
                if self.current_page < self.pages_count.saturating_sub(1) {
                    self.current_page += 1;
                } else {
                    self.current_page = 0;
                }
            }
            CycleDir::Previous => {
                if self.current_page > 0 {
                    self.current_page -= 1;
                } else {
                    self.current_page = self.pages_count.saturating_sub(1);
                }
            }
        }

        self.update_shelf(false, hub, rq, context);
        self.update_bottom_bar(rq, context);
    }

    fn go_to_status_change(
        &mut self,
        dir: CycleDir,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if self.pages_count < 2 {
            return;
        }

        let max_items = self.children[self.shelf_index]
            .as_ref()
            .expect_ref::<Shelf>()
            .max_items();
        let index_lower = self.current_page * max_items;
        let index_upper = (index_lower + max_items).min(self.visible_books.len());
        let book_index = match dir {
            CycleDir::Next => index_upper.saturating_sub(1),
            CycleDir::Previous => index_lower,
        };
        let status = self.visible_books[book_index].simple_status();

        let page = match dir {
            CycleDir::Next => self.visible_books[book_index + 1..]
                .iter()
                .position(|info| info.simple_status() != status)
                .map(|delta| self.current_page + 1 + delta / max_items),
            CycleDir::Previous => self.visible_books[..book_index]
                .iter()
                .rev()
                .position(|info| info.simple_status() != status)
                .map(|delta| self.current_page - 1 - delta / max_items),
        };

        if let Some(page) = page {
            self.current_page = page;
            self.update_shelf(false, hub, rq, context);
            self.update_bottom_bar(rq, context);
        }
    }

    // NOTE: This function assumes that the shelf wasn't resized.
    fn refresh_visibles(
        &mut self,
        update: bool,
        reset_page: bool,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let (files, _) = context
            .library
            .list(&self.current_directory, self.query.as_ref(), false);
        self.visible_books = files;

        let max_items = {
            let shelf = self.child(self.shelf_index).expect_ref::<Shelf>();
            shelf.max_items()
        };

        self.pages_count = (self.visible_books.len() as f32 / max_items as f32).ceil() as usize;

        if reset_page {
            self.current_page = 0;
        } else if self.current_page >= self.pages_count {
            self.current_page = self.pages_count.saturating_sub(1);
        }

        if update {
            self.update_shelf(false, hub, rq, context);
            self.update_bottom_bar(rq, context);
        }
    }

    fn update_first_column(&mut self, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        let selected_library = context.settings.selected_library;
        self.children[self.shelf_index]
            .as_mut()
            .expect_mut::<Shelf>()
            .set_first_column(context.settings.libraries[selected_library].first_column);
        self.update_shelf(false, hub, rq, context);
    }

    fn update_library_view(&mut self, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        let selected_library = context.settings.selected_library;
        self.children[self.shelf_index]
            .as_mut()
            .expect_mut::<Shelf>()
            .set_library_view(context.settings.libraries[selected_library].library_view);
        self.update_shelf(true, hub, rq, context);
        self.update_bottom_bar(rq, context);
    }

    fn update_shelf(
        &mut self,
        was_resized: bool,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let shelf = self.children[self.shelf_index]
            .as_mut()
            .expect_mut::<Shelf>();
        if was_resized {
            shelf.resize();
        }
        let max_items = shelf.max_items();

        if was_resized {
            let page_position = if self.visible_books.is_empty() {
                0.0
            } else {
                self.current_page as f32 * (max_items as f32 / self.visible_books.len() as f32)
            };

            let mut page_guess = page_position * self.visible_books.len() as f32 / max_items as f32;
            let page_ceil = page_guess.ceil();

            if (page_ceil - page_guess).abs() < f32::EPSILON {
                page_guess = page_ceil;
            }

            self.pages_count = (self.visible_books.len() as f32 / max_items as f32).ceil() as usize;
            self.current_page = (page_guess as usize).min(self.pages_count.saturating_sub(1));
        }

        let index_lower = self.current_page * max_items;
        let index_upper = (index_lower + max_items).min(self.visible_books.len());

        shelf.update(
            &self.visible_books[index_lower..index_upper],
            empty_text(
                &context.library,
                &self.visible_books,
                &self.current_directory,
                self.query.is_some(),
            ),
            hub,
            rq,
            context,
        );
    }

    fn update_top_bar(&mut self, search_visible: bool, rq: &mut RenderQueue) {
        if let Some(index) = locate::<TopBar>(self) {
            let top_bar = self.children[index].as_mut().expect_mut::<TopBar>();
            let name = if search_visible { "back" } else { "search" };
            top_bar.update_root_icon(name, rq);
            top_bar.update_title_label(&self.sort_method.title(), rq);
        }
    }

    fn update_bottom_bar(&mut self, rq: &mut RenderQueue, context: &Context) {
        if let Some(index) = rlocate::<BottomBar>(self) {
            let bottom_bar = self.children[index].as_mut().expect_mut::<BottomBar>();
            let filter = self.query.is_some() || self.current_directory != context.library.home;
            let selected_library = context.settings.selected_library;
            let library_settings = &context.settings.libraries[selected_library];
            bottom_bar.update_library_label(
                &library_settings.name,
                self.visible_books.len(),
                filter,
                rq,
            );
            bottom_bar.update_status(reader_hub::status_text(context), rq);
            bottom_bar.update_page_label(self.current_page, self.pages_count, rq);
            bottom_bar.update_icons(self.current_page, self.pages_count, rq);
        }
    }

    fn toggle_keyboard(
        &mut self,
        enable: bool,
        update: bool,
        id: Option<ViewId>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let dpi = CURRENT_DEVICE.dpi;
        let (small_height, big_height) = (
            scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32,
            scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32,
        );
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (small_thickness, big_thickness) = halves(thickness);
        let has_search_bar = self.children[self.shelf_index + 2].is::<SearchBar>();

        if let Some(index) = rlocate::<Keyboard>(self) {
            if enable {
                return;
            }

            let y_min = self.child(self.shelf_index + 1).rect().min.y;
            let mut rect = *self.child(index).rect();
            rect.absorb(self.child(index - 1).rect());

            self.children.drain(index - 1..=index);

            let delta_y = rect.height() as i32;

            if has_search_bar {
                for i in self.shelf_index + 1..=self.shelf_index + 2 {
                    let shifted_rect = *self.child(i).rect() + pt!(0, delta_y);
                    self.child_mut(i).resize(shifted_rect, hub, rq, context);
                }
            }

            context.kb_rect = Rectangle::default();
            hub.send(Event::Focus(None)).ok();
            if update {
                let rect = rect![self.rect.min.x, y_min, self.rect.max.x, y_min + delta_y];
                rq.add(RenderData::expose(rect, UpdateMode::Gui));
            }
        } else {
            if !enable {
                return;
            }

            let index =
                rlocate::<BottomBar>(self).expect("the home screen always has its bottom bar") - 1;
            let mut kb_rect = rect![
                self.rect.min.x,
                self.rect.max.y - (small_height + 3 * big_height) as i32 + big_thickness,
                self.rect.max.x,
                self.rect.max.y - small_height - small_thickness
            ];

            let number = matches!(id, Some(ViewId::GoToPageInput));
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

            let delta_y = kb_rect.height() as i32 + thickness;

            if has_search_bar {
                for i in self.shelf_index + 1..=self.shelf_index + 2 {
                    let shifted_rect = *self.child(i).rect() + pt!(0, -delta_y);
                    self.child_mut(i).resize(shifted_rect, hub, rq, context);
                }
            }
        }

        if update {
            if enable {
                if has_search_bar {
                    for i in self.shelf_index + 1..=self.shelf_index + 4 {
                        let update_mode = if (i - self.shelf_index) == 1 {
                            UpdateMode::Partial
                        } else {
                            UpdateMode::Gui
                        };
                        rq.add(RenderData::new(
                            self.child(i).id(),
                            *self.child(i).rect(),
                            update_mode,
                        ));
                    }
                } else {
                    for i in self.shelf_index + 1..=self.shelf_index + 2 {
                        rq.add(RenderData::new(
                            self.child(i).id(),
                            *self.child(i).rect(),
                            UpdateMode::Gui,
                        ));
                    }
                }
            } else if has_search_bar {
                for i in self.shelf_index + 1..=self.shelf_index + 2 {
                    rq.add(RenderData::new(
                        self.child(i).id(),
                        *self.child(i).rect(),
                        UpdateMode::Gui,
                    ));
                }
            }
        }
    }

    fn toggle_navigation_bar(
        &mut self,
        enable: Option<bool>,
        update: bool,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let dpi = CURRENT_DEVICE.dpi;
        let (small_height, big_height) = (
            scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32,
            scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32,
        );
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (small_thickness, _) = halves(thickness);

        if let Some(index) = locate::<NavigationBar>(self) {
            if let Some(true) = enable {
                return;
            }

            let mut rect = *self.child(index).rect();
            rect.absorb(self.child(index + 1).rect());
            let delta_y = rect.height() as i32;

            // Remove the navigation bar and its separator.
            self.children.drain(index..=index + 1);
            self.shelf_index -= 2;
            context.settings.home.navigation_bar = false;

            // Move the shelf's top edge up.
            self.children[self.shelf_index].rect_mut().min.y -= delta_y;
        } else {
            if let Some(false) = enable {
                return;
            }

            let sp_rect = *self.child(1).rect() + pt!(0, small_height);

            let separator = Filler::new(sp_rect, BLACK);
            self.children
                .insert(2, Box::new(separator) as Box<dyn View>);

            let mut nav_bar = NavigationBar::new(
                rect![
                    self.rect.min.x,
                    sp_rect.min.y - small_height + thickness,
                    self.rect.max.x,
                    sp_rect.min.y
                ],
                self.rect.max.y - small_height - big_height - small_thickness,
                context.settings.home.max_levels,
            );
            let (_, dirs) = context.library.list(&self.current_directory, None, true);
            nav_bar.set_path(&self.current_directory, &dirs, rq, context);
            self.children.insert(2, Box::new(nav_bar) as Box<dyn View>);

            self.shelf_index += 2;
            context.settings.home.navigation_bar = true;

            self.adjust_shelf_top_edge();
        }

        if update {
            for i in 2..self.shelf_index {
                rq.add(RenderData::new(
                    self.child(i).id(),
                    *self.child(i).rect(),
                    UpdateMode::Gui,
                ));
            }

            self.update_shelf(true, hub, rq, context);
            self.update_bottom_bar(rq, context);
        }
    }

    fn toggle_search_bar(
        &mut self,
        enable: Option<bool>,
        update: bool,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let dpi = CURRENT_DEVICE.dpi;
        let (small_height, big_height) = (
            scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32,
            scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32,
        );
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let delta_y = small_height;
        let search_visible: bool;
        let mut has_keyboard = false;

        if let Some(index) = rlocate::<SearchBar>(self) {
            if let Some(true) = enable {
                return;
            }

            if let Some(ViewId::HomeSearchInput) = self.focus {
                self.toggle_keyboard(
                    false,
                    false,
                    Some(ViewId::HomeSearchInput),
                    hub,
                    rq,
                    context,
                );
            }

            // Remove the search bar and its separator.
            self.children.drain(index - 1..=index);

            // Move the shelf's bottom edge.
            self.children[self.shelf_index].rect_mut().max.y += delta_y;

            if context.settings.home.navigation_bar {
                let nav_bar = self.children[self.shelf_index - 2].expect_mut::<NavigationBar>();
                nav_bar.vertical_limit += delta_y;
            }

            self.query = None;
            search_visible = false;
        } else {
            if let Some(false) = enable {
                return;
            }

            let sp_rect = *self.child(self.shelf_index + 1).rect() - pt!(0, delta_y);
            let search_bar = SearchBar::new(
                rect![
                    self.rect.min.x,
                    sp_rect.max.y,
                    self.rect.max.x,
                    sp_rect.max.y + delta_y - thickness
                ],
                ViewId::HomeSearchInput,
                "Titre, auteur, série",
                "",
                true,
                context,
            );
            self.children
                .insert(self.shelf_index + 1, Box::new(search_bar) as Box<dyn View>);

            let separator = Filler::new(sp_rect, BLACK);
            self.children
                .insert(self.shelf_index + 1, Box::new(separator) as Box<dyn View>);

            // Move the shelf's bottom edge.
            self.children[self.shelf_index].rect_mut().max.y -= delta_y;

            if context.settings.home.navigation_bar {
                let rect = *self.children[self.shelf_index].rect();
                let y_shift = rect.height() as i32 - (big_height - thickness);
                let nav_bar = self.children[self.shelf_index - 2].expect_mut::<NavigationBar>();
                nav_bar.vertical_limit -= delta_y;

                // Shrink the nav bar.
                if y_shift < 0 {
                    let y_shift = nav_bar.shrink(y_shift, &mut context.fonts);
                    self.children[self.shelf_index].rect_mut().min.y += y_shift;
                    *self.children[self.shelf_index - 1].rect_mut() += pt!(0, y_shift);
                }
            }

            if self.query.is_none() {
                if rlocate::<Keyboard>(self).is_none() {
                    self.toggle_keyboard(
                        true,
                        false,
                        Some(ViewId::HomeSearchInput),
                        hub,
                        rq,
                        context,
                    );
                    has_keyboard = true;
                }

                hub.send(Event::Focus(Some(ViewId::HomeSearchInput))).ok();
            }

            search_visible = true;
        }

        if update {
            if !search_visible {
                self.refresh_visibles(false, true, hub, rq, context);
            }

            self.update_top_bar(search_visible, rq);

            if search_visible {
                rq.add(RenderData::new(
                    self.child(self.shelf_index - 1).id(),
                    *self.child(self.shelf_index - 1).rect(),
                    UpdateMode::Partial,
                ));
                let mut rect = *self.child(self.shelf_index).rect();
                rect.max.y = self.child(self.shelf_index + 1).rect().min.y;
                // Render the part of the shelf that isn't covered.
                self.update_shelf(true, hub, &mut RenderQueue::new(), context);
                rq.add(RenderData::new(
                    self.child(self.shelf_index).id(),
                    rect,
                    UpdateMode::Partial,
                ));
                // Render the views on top of the shelf.
                rect.min.y = rect.max.y;
                let end_index = self.shelf_index + if has_keyboard { 4 } else { 2 };
                rect.max.y = self.child(end_index).rect().max.y;
                rq.add(RenderData::expose(rect, UpdateMode::Partial));
            } else {
                for i in self.shelf_index - 1..=self.shelf_index + 1 {
                    if i == self.shelf_index {
                        self.update_shelf(true, hub, rq, context);
                        continue;
                    }
                    rq.add(RenderData::new(
                        self.child(i).id(),
                        *self.child(i).rect(),
                        UpdateMode::Partial,
                    ));
                }
            }

            self.update_bottom_bar(rq, context);
        }
    }

    fn toggle_rename_document(
        &mut self,
        enable: Option<bool>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::RenameDocument) {
            if let Some(true) = enable {
                return;
            }
            self.target_document = None;
            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);
            if let Some(ViewId::RenameDocumentInput) = self.focus {
                self.toggle_keyboard(
                    false,
                    true,
                    Some(ViewId::RenameDocumentInput),
                    hub,
                    rq,
                    context,
                );
            }
        } else {
            if let Some(false) = enable {
                return;
            }
            let mut ren_doc = NamedInput::new(
                "Renommer le document".to_string(),
                ViewId::RenameDocument,
                ViewId::RenameDocumentInput,
                21,
                context,
            );
            if let Some(text) = self
                .target_document
                .as_ref()
                .and_then(|path| path.file_name())
                .and_then(|file_name| file_name.to_str())
            {
                ren_doc.set_text(text, rq, context);
            }
            rq.add(RenderData::new(
                ren_doc.id(),
                *ren_doc.rect(),
                UpdateMode::Gui,
            ));
            hub.send(Event::Focus(Some(ViewId::RenameDocumentInput)))
                .ok();
            self.children.push(Box::new(ren_doc) as Box<dyn View>);
        }
    }

    fn toggle_go_to_page(
        &mut self,
        enable: Option<bool>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::GoToPage) {
            if let Some(true) = enable {
                return;
            }
            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);
            if let Some(ViewId::GoToPageInput) = self.focus {
                self.toggle_keyboard(false, true, Some(ViewId::GoToPageInput), hub, rq, context);
            }
        } else {
            if let Some(false) = enable {
                return;
            }
            if self.pages_count < 2 {
                return;
            }
            let go_to_page = NamedInput::new(
                "Aller à la page".to_string(),
                ViewId::GoToPage,
                ViewId::GoToPageInput,
                4,
                context,
            );
            rq.add(RenderData::new(
                go_to_page.id(),
                *go_to_page.rect(),
                UpdateMode::Gui,
            ));
            hub.send(Event::Focus(Some(ViewId::GoToPageInput))).ok();
            self.children.push(Box::new(go_to_page) as Box<dyn View>);
        }
    }

    fn toggle_sort_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::SortMenu) {
            if let Some(true) = enable {
                return;
            }
            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }
            let mut entries = vec![
                EntryKind::RadioButton(
                    "Date d'ouverture".to_string(),
                    EntryId::Sort(SortMethod::Opened),
                    self.sort_method == SortMethod::Opened,
                ),
                EntryKind::RadioButton(
                    "Date d'ajout".to_string(),
                    EntryId::Sort(SortMethod::Added),
                    self.sort_method == SortMethod::Added,
                ),
                EntryKind::RadioButton(
                    "État".to_string(),
                    EntryId::Sort(SortMethod::Status),
                    self.sort_method == SortMethod::Status,
                ),
                EntryKind::RadioButton(
                    "Progression".to_string(),
                    EntryId::Sort(SortMethod::Progress),
                    self.sort_method == SortMethod::Progress,
                ),
                EntryKind::RadioButton(
                    "Auteur".to_string(),
                    EntryId::Sort(SortMethod::Author),
                    self.sort_method == SortMethod::Author,
                ),
                EntryKind::RadioButton(
                    "Titre".to_string(),
                    EntryId::Sort(SortMethod::Title),
                    self.sort_method == SortMethod::Title,
                ),
                EntryKind::RadioButton(
                    "Année".to_string(),
                    EntryId::Sort(SortMethod::Year),
                    self.sort_method == SortMethod::Year,
                ),
                EntryKind::RadioButton(
                    "Série".to_string(),
                    EntryId::Sort(SortMethod::Series),
                    self.sort_method == SortMethod::Series,
                ),
                EntryKind::RadioButton(
                    "Taille du fichier".to_string(),
                    EntryId::Sort(SortMethod::Size),
                    self.sort_method == SortMethod::Size,
                ),
                EntryKind::RadioButton(
                    "Type de fichier".to_string(),
                    EntryId::Sort(SortMethod::Kind),
                    self.sort_method == SortMethod::Kind,
                ),
                EntryKind::RadioButton(
                    "Nom de fichier".to_string(),
                    EntryId::Sort(SortMethod::FileName),
                    self.sort_method == SortMethod::FileName,
                ),
                EntryKind::RadioButton(
                    "Chemin du fichier".to_string(),
                    EntryId::Sort(SortMethod::FilePath),
                    self.sort_method == SortMethod::FilePath,
                ),
                EntryKind::Separator,
                EntryKind::CheckBox(
                    "Inverser le tri".to_string(),
                    EntryId::ReverseOrder,
                    self.reverse_order,
                ),
            ];
            if reader_hub::is_active(context) {
                entries.insert(
                    entries.len() - 2,
                    EntryKind::RadioButton(
                        "Rang".to_string(),
                        EntryId::Sort(SortMethod::Rank),
                        self.sort_method == SortMethod::Rank,
                    ),
                );
            }
            let sort_menu = Menu::new(rect, ViewId::SortMenu, MenuKind::DropDown, entries, context);
            rq.add(RenderData::new(
                sort_menu.id(),
                *sort_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children.push(Box::new(sort_menu) as Box<dyn View>);
        }
    }

    fn book_index(&self, index: usize) -> usize {
        let max_items = self
            .child(self.shelf_index)
            .expect_ref::<Shelf>()
            .max_items();
        let index_lower = self.current_page * max_items;
        (index_lower + index).min(self.visible_books.len())
    }

    fn toggle_book_menu(
        &mut self,
        index: usize,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::BookMenu) {
            if let Some(true) = enable {
                return;
            }
            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }

            let book_index = self.book_index(index);
            let info = &self.visible_books[book_index];
            let path = &info.file.path;

            let mut entries = Vec::new();

            let synced = reader_hub::is_synced(context, info);
            entries.extend(navigation_entries(&context.library.home, info, synced));

            if !entries.is_empty() {
                entries.push(EntryKind::Separator);
            }

            entries.extend(mark_entries(path, info.simple_status()));

            let file_entries = file_entries(path, synced);
            if !file_entries.is_empty() {
                entries.push(EntryKind::Separator);
                entries.extend(file_entries);
            }

            let book_menu = Menu::new(
                rect,
                ViewId::BookMenu,
                MenuKind::Contextual,
                entries,
                context,
            );
            rq.add(RenderData::new(
                book_menu.id(),
                *book_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children.push(Box::new(book_menu) as Box<dyn View>);
        }
    }

    fn toggle_library_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::LibraryMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }

            let selected_library = context.settings.selected_library;
            let library_settings = &context.settings.libraries[selected_library];

            let libraries: Vec<EntryKind> = context
                .settings
                .libraries
                .iter()
                .enumerate()
                .map(|(index, lib)| {
                    EntryKind::RadioButton(
                        lib.name.clone(),
                        EntryId::LoadLibrary(index),
                        index == selected_library,
                    )
                })
                .collect();

            // Reader hub's library is kept by the sync: importing or flushing it by hand is useless.
            let database = if reader_hub::is_active(context) {
                Vec::new()
            } else {
                vec![
                    EntryKind::Command("Importer".to_string(), EntryId::Import),
                    EntryKind::Command("Enregistrer".to_string(), EntryId::Flush),
                ]
            };

            let mut entries = vec![EntryKind::SubMenu("Bibliothèque".to_string(), libraries)];

            if reader_hub::is_active(context) {
                entries.insert(
                    0,
                    EntryKind::Command(
                        reader_hub::sync_label(context).to_string(),
                        EntryId::ReaderHubSync,
                    ),
                );
                entries.insert(
                    1,
                    EntryKind::Command(reader_hub::update_label(context), EntryId::ReaderHubUpdate),
                );
            }

            if !database.is_empty() {
                entries.push(EntryKind::SubMenu("Base de données".to_string(), database));
            }

            entries.push(EntryKind::Separator);

            let library_view = library_settings.library_view;
            entries.push(EntryKind::RadioButton(
                "Texte seul".to_string(),
                EntryId::LibraryView(LibraryView::TextOnly),
                library_view == LibraryView::TextOnly,
            ));
            entries.push(EntryKind::RadioButton(
                "Vignettes".to_string(),
                EntryId::LibraryView(LibraryView::Thumbnail),
                library_view == LibraryView::Thumbnail,
            ));
            entries.push(EntryKind::RadioButton(
                "Couvertures".to_string(),
                EntryId::LibraryView(LibraryView::Cover),
                library_view == LibraryView::Cover,
            ));
            entries.push(EntryKind::Separator);

            let first_column = library_settings.first_column;
            entries.push(EntryKind::RadioButton(
                "Titre et auteur".to_string(),
                EntryId::FirstColumn(FirstColumn::TitleAndAuthor),
                first_column == FirstColumn::TitleAndAuthor,
            ));
            entries.push(EntryKind::RadioButton(
                "Nom de fichier".to_string(),
                EntryId::FirstColumn(FirstColumn::FileName),
                first_column == FirstColumn::FileName,
            ));

            let library_menu = Menu::new(
                rect,
                ViewId::LibraryMenu,
                MenuKind::DropDown,
                entries,
                context,
            );
            rq.add(RenderData::new(
                library_menu.id(),
                *library_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children.push(Box::new(library_menu) as Box<dyn View>);
        }
    }

    fn set_status(
        &mut self,
        path: &Path,
        status: SimpleStatus,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        context.library.set_status(path, status);
        // At once: after a stop, the old status would go to the server as a new gesture. Not in
        // `Library::set_status`, which a sync calls before it has the position to go with it.
        context.library.flush_reading_states();

        // Is the current sort method affected by this change?
        if self.sort_method.is_status_related() {
            self.sort(false, hub, rq, context);
        }

        self.refresh_visibles(true, false, hub, rq, context);
    }

    fn rename(
        &mut self,
        path: &Path,
        file_name: &str,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> Result<(), Error> {
        context.library.rename(path, file_name)?;
        self.refresh_visibles(true, false, hub, rq, context);
        Ok(())
    }

    fn ask_removal(&mut self, path: &Path, rq: &mut RenderQueue, context: &mut Context) {
        let font = font_from_style(&mut context.fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
        // The widest line of a dialog.
        let max_width = context.display.dims.0 as i32 - 3 * font.em() as i32;
        let name = cut_middle(&file_name(path), |name| {
            font.plan(name, None, None).width <= max_width
        });
        let lines = vec!["Supprimer définitivement ce livre ?".to_string(), name];
        let event = Event::Select(EntryId::ConfirmedRemove(path.to_path_buf()));
        let dialog = Dialog::question(ViewId::RemoveDialog, lines, event, context);
        rq.add(RenderData::new(
            dialog.id(),
            *dialog.rect(),
            UpdateMode::Gui,
        ));
        self.children.push(Box::new(dialog));
    }

    fn remove(&mut self, path: &Path, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        if let Err(e) = context.library.remove(path) {
            eprintln!("Can't remove {}: {:#}.", path.display(), e);
            context
                .notices
                .push(format!("Impossible de supprimer {}.", file_name(path)));
        }
        self.refresh_visibles(true, false, hub, rq, context);
    }

    fn set_reverse_order(
        &mut self,
        value: bool,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        self.reverse_order = value;
        self.current_page = 0;
        self.sort(true, hub, rq, context);
    }

    fn set_sort_method(
        &mut self,
        sort_method: SortMethod,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        self.sort_method = sort_method;
        self.reverse_order = sort_method.reverse_order();

        if let Some(index) = locate_by_id(self, ViewId::SortMenu) {
            self.child_mut(index)
                .children_mut()
                .last_mut()
                .expect("the sort menu has entries")
                .expect_mut::<MenuEntry>()
                .update(sort_method.reverse_order(), rq);
        }

        self.current_page = 0;
        self.sort(true, hub, rq, context);
    }

    fn sort(&mut self, update: bool, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        context.library.sort(self.sort_method, self.reverse_order);
        // Listed again, not sorted in place: the server's order can't be got back by comparing.
        self.refresh_visibles(false, false, hub, rq, context);

        if update {
            self.update_shelf(false, hub, rq, context);
            let search_visible = rlocate::<SearchBar>(self).is_some();
            self.update_top_bar(search_visible, rq);
            self.update_bottom_bar(rq, context);
        }
    }

    fn load_library(
        &mut self,
        index: usize,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if index == context.settings.selected_library {
            return;
        }

        let library_settings = context.settings.libraries[index].clone();
        let Ok(library) = Library::new(&library_settings.path)
            .map_err(|e| eprintln!("Can't load library: {:#}.", e))
        else {
            return;
        };

        self.current_directory = PathBuf::new();

        let mut update_top_bar = false;

        if self.query.is_some() {
            self.toggle_search_bar(Some(false), false, hub, rq, context);
            update_top_bar = true;
        }

        context.library.flush();

        context.library = library;
        context.settings.selected_library = index;
        reader_hub::library_loaded(context);

        if self.sort_method != library_settings.sort_method {
            self.sort_method = library_settings.sort_method;
            self.reverse_order = library_settings.sort_method.reverse_order();
            update_top_bar = true;
        }

        context.library.sort(self.sort_method, self.reverse_order);

        if update_top_bar {
            let search_visible = rlocate::<SearchBar>(self).is_some();
            self.update_top_bar(search_visible, rq);
        }

        if let Some(shelf) = self.children[self.shelf_index]
            .as_mut()
            .downcast_mut::<Shelf>()
        {
            shelf.set_first_column(library_settings.first_column);
            shelf.set_library_view(library_settings.library_view);
        }

        if let Some(index) = locate::<NavigationBar>(self) {
            self.children[index].expect_mut::<NavigationBar>().clear();
        }
        let dir = context.library.remembered_dir();
        self.select_directory(&dir, hub, rq, context);
    }

    fn import(&mut self, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        context.library.import(&context.settings.import);
        context.library.sort(self.sort_method, self.reverse_order);
        self.refresh_visibles(true, false, hub, rq, context);
    }

    fn flush(&mut self, context: &mut Context) {
        context.library.flush();
    }

    fn reseed(&mut self, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        context.library.sort(self.sort_method, self.reverse_order);
        self.refresh_visibles(true, false, hub, &mut RenderQueue::new(), context);

        if let Some(top_bar) = self.child_mut(0).downcast_mut::<TopBar>() {
            top_bar.reseed(&mut RenderQueue::new(), context);
        }

        rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
    }
}

impl Home {
    fn update_frontlight_icon(&mut self, rq: &mut RenderQueue, context: &mut Context) {
        if let Some(index) = locate::<TopBar>(self) {
            self.child_mut(index)
                .expect_mut::<TopBar>()
                .update_frontlight_icon(rq, context);
        }
    }
}

impl View for Home {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        _bus: &mut Bus,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        if let Event::Gesture(ref ge) = *evt {
            if let Some((start, end)) = stroke_ends(ge) {
                if let Some((edge, up)) =
                    edge_swipe(start, end, self.rect, band_width(), has_warmth())
                {
                    let above: Vec<Rectangle> = self.children[self.shelf_index + 1..]
                        .iter()
                        .filter(|c| !c.is::<Notification>())
                        .map(|c| *c.rect())
                        .collect();
                    if shelf_stroke(start, end, *self.children[self.shelf_index].rect(), &above) {
                        let switched_on =
                            adjust_light(edge, up, self.rect.height() as i32, context);
                        if switched_on {
                            self.update_frontlight_icon(rq, context);
                        }
                        return true;
                    }
                }
            }
        }

        match *evt {
            Event::Gesture(GestureEvent::Swipe {
                dir, start, end, ..
            }) => {
                match dir {
                    Dir::South
                        if self.children[0].rect().includes(start)
                            && self.children[self.shelf_index].rect().includes(end) =>
                    {
                        if !context.settings.home.navigation_bar {
                            self.toggle_navigation_bar(Some(true), true, hub, rq, context);
                        }
                    }
                    Dir::North
                        if self.children[self.shelf_index].rect().includes(start)
                            && self.children[0].rect().includes(end) =>
                    {
                        if context.settings.home.navigation_bar {
                            self.toggle_navigation_bar(Some(false), true, hub, rq, context);
                        }
                    }
                    _ => (),
                }
                true
            }
            Event::Gesture(GestureEvent::Rotate { quarter_turns, .. }) if quarter_turns != 0 => {
                let (_, dir) = CURRENT_DEVICE.mirroring_scheme();
                let n = (4 + (context.display.rotation - dir * quarter_turns)) % 4;
                hub.send(Event::Select(EntryId::Rotate(n))).ok();
                true
            }
            Event::Gesture(GestureEvent::Arrow { dir, .. }) => {
                match dir {
                    Dir::West => self.go_to_page(0, hub, rq, context),
                    Dir::East => {
                        let pages_count = self.pages_count;
                        self.go_to_page(pages_count.saturating_sub(1), hub, rq, context);
                    }
                    Dir::North => {
                        let path = context.library.home.clone();
                        self.select_directory(&path, hub, rq, context);
                        context.library.remember_dir(&self.current_directory);
                    }
                    Dir::South => self.toggle_search_bar(None, true, hub, rq, context),
                };
                true
            }
            Event::Gesture(GestureEvent::Corner { dir, .. }) => {
                match dir {
                    DiagDir::NorthWest | DiagDir::SouthWest => {
                        self.go_to_status_change(CycleDir::Previous, hub, rq, context)
                    }
                    DiagDir::NorthEast | DiagDir::SouthEast => {
                        self.go_to_status_change(CycleDir::Next, hub, rq, context)
                    }
                };
                true
            }
            Event::Focus(v) => {
                if self.focus != v {
                    self.focus = v;
                    if v.is_some() {
                        self.toggle_keyboard(true, true, v, hub, rq, context);
                    }
                }
                true
            }
            Event::Toggle(ViewId::GoToPage) => {
                self.toggle_go_to_page(None, hub, rq, context);
                true
            }
            Event::Toggle(ViewId::SearchBar) => {
                self.toggle_search_bar(None, true, hub, rq, context);
                true
            }
            Event::ToggleNear(ViewId::TitleMenu, rect) => {
                self.toggle_sort_menu(rect, None, rq, context);
                true
            }
            Event::ToggleBookMenu(rect, index) => {
                self.toggle_book_menu(index, rect, None, rq, context);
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
            Event::ToggleNear(ViewId::LibraryMenu, rect) => {
                self.toggle_library_menu(rect, None, rq, context);
                true
            }
            Event::Close(ViewId::SearchBar) => {
                self.toggle_search_bar(Some(false), true, hub, rq, context);
                true
            }
            Event::Close(ViewId::SortMenu) => {
                self.toggle_sort_menu(Rectangle::default(), Some(false), rq, context);
                true
            }
            Event::Close(ViewId::LibraryMenu) => {
                self.toggle_library_menu(Rectangle::default(), Some(false), rq, context);
                true
            }
            Event::Close(ViewId::MainMenu) => {
                toggle_main_menu(self, Rectangle::default(), Some(false), rq, context);
                true
            }
            Event::Close(ViewId::GoToPage) => {
                self.toggle_go_to_page(Some(false), hub, rq, context);
                true
            }
            Event::Close(ViewId::RenameDocument) => {
                self.toggle_rename_document(Some(false), hub, rq, context);
                true
            }
            Event::Select(EntryId::Sort(sort_method)) => {
                let selected_library = context.settings.selected_library;
                context.settings.libraries[selected_library].sort_method = sort_method;
                self.set_sort_method(sort_method, hub, rq, context);
                true
            }
            Event::Select(EntryId::ReverseOrder) => {
                let next_value = !self.reverse_order;
                self.set_reverse_order(next_value, hub, rq, context);
                true
            }
            Event::Select(EntryId::LoadLibrary(index)) => {
                self.load_library(index, hub, rq, context);
                true
            }
            Event::Select(EntryId::Import) => {
                self.import(hub, rq, context);
                true
            }
            Event::Select(EntryId::Flush) => {
                self.flush(context);
                true
            }
            Event::Select(EntryId::SetStatus(ref path, status)) => {
                self.set_status(path, status, hub, rq, context);
                reader_hub::sync(context, false);
                true
            }
            Event::Select(EntryId::ReaderHubSync) => {
                reader_hub::sync(context, true);
                true
            }
            Event::Select(EntryId::ReaderHubUpdate) => {
                reader_hub::update_selected(context);
                true
            }
            Event::ReaderHub(ref notice) => {
                if reader_hub::on_notice(context, notice) {
                    // The manifest may change the libraries: list the directory again,
                    // staying on the page the reader was looking at.
                    let shown = mem::take(&mut self.current_directory);
                    let dir = context.library.fallback_dir(&shown);
                    let page = if dir == shown { self.current_page } else { 0 };
                    if let Some(index) = locate::<NavigationBar>(self) {
                        self.children[index].expect_mut::<NavigationBar>().clear();
                    }
                    context.library.sort(self.sort_method, self.reverse_order);
                    self.select_directory(&dir, hub, rq, context);
                    if page > 0 {
                        let last = self.pages_count.saturating_sub(1);
                        self.go_to_page(page.min(last), hub, rq, context);
                    }
                } else {
                    self.update_bottom_bar(rq, context);
                }
                true
            }
            Event::Select(EntryId::FirstColumn(first_column)) => {
                let selected_library = context.settings.selected_library;
                context.settings.libraries[selected_library].first_column = first_column;
                self.update_first_column(hub, rq, context);
                true
            }
            Event::Select(EntryId::LibraryView(library_view)) => {
                let selected_library = context.settings.selected_library;
                context.settings.libraries[selected_library].library_view = library_view;
                self.update_library_view(hub, rq, context);
                true
            }
            Event::Submit(ViewId::HomeSearchInput, ref text) => {
                self.query = BookQuery::new(text);
                if self.query.is_some() {
                    self.toggle_keyboard(false, false, None, hub, rq, context);
                    // Render the search bar and its separator.
                    for i in self.shelf_index + 1..=self.shelf_index + 2 {
                        rq.add(RenderData::new(
                            self.child(i).id(),
                            *self.child(i).rect(),
                            UpdateMode::Gui,
                        ));
                    }
                    self.refresh_visibles(true, true, hub, rq, context);
                } else {
                    context.notices.push("Recherche non valide.".to_string());
                }
                true
            }
            Event::Submit(ViewId::GoToPageInput, ref text) => {
                if text == "(" {
                    self.go_to_page(0, hub, rq, context);
                } else if text == ")" {
                    self.go_to_page(self.pages_count.saturating_sub(1), hub, rq, context);
                } else if text == "_" {
                    let index = (context.rng.next_u64() % self.pages_count as u64) as usize;
                    self.go_to_page(index, hub, rq, context);
                } else if let Ok(index) = text.parse::<usize>() {
                    self.go_to_page(index.saturating_sub(1), hub, rq, context);
                }
                true
            }
            Event::Submit(ViewId::RenameDocumentInput, ref file_name) => {
                if let Some(ref path) = self.target_document.take() {
                    self.rename(path, file_name, hub, rq, context)
                        .map_err(|e| eprintln!("Can't rename document: {:#}.", e))
                        .ok();
                }
                true
            }
            Event::NavigationBarResized(_) => {
                self.adjust_shelf_top_edge();
                self.update_shelf(true, hub, rq, context);
                self.update_bottom_bar(rq, context);
                for i in self.shelf_index - 2..=self.shelf_index - 1 {
                    rq.add(RenderData::new(
                        self.child(i).id(),
                        *self.child(i).rect(),
                        UpdateMode::Gui,
                    ));
                }
                true
            }
            Event::Select(EntryId::Rename(ref path)) => {
                self.target_document = Some(path.clone());
                self.toggle_rename_document(Some(true), hub, rq, context);
                true
            }
            Event::Select(EntryId::Remove(ref path)) => {
                self.ask_removal(path, rq, context);
                true
            }
            Event::Select(EntryId::ConfirmedRemove(ref path)) => {
                self.remove(path, hub, rq, context);
                true
            }
            Event::SelectDirectory(ref path)
            | Event::Select(EntryId::SelectDirectory(ref path)) => {
                self.select_directory(path, hub, rq, context);
                context.library.remember_dir(&self.current_directory);
                true
            }
            Event::ToggleSelectDirectory(ref path) => {
                self.toggle_select_directory(path, hub, rq, context);
                context.library.remember_dir(&self.current_directory);
                true
            }
            Event::Select(EntryId::SearchAuthor(ref author)) => {
                let text = format!("'a {}", author);
                let query = BookQuery::new(&text);
                if query.is_some() {
                    self.query = query;
                    self.toggle_search_bar(Some(true), false, hub, rq, context);
                    self.toggle_keyboard(false, false, None, hub, rq, context);
                    if let Some(search_bar) =
                        self.children[self.shelf_index + 2].downcast_mut::<SearchBar>()
                    {
                        search_bar.set_text(&text, rq, context);
                    }
                    // Render the search bar and its separator.
                    for i in self.shelf_index + 1..=self.shelf_index + 2 {
                        rq.add(RenderData::new(
                            self.child(i).id(),
                            *self.child(i).rect(),
                            UpdateMode::Gui,
                        ));
                    }
                    self.refresh_visibles(true, true, hub, rq, context);
                }
                true
            }
            Event::GoTo(location) => {
                self.go_to_page(location as usize, hub, rq, context);
                true
            }
            Event::Chapter(dir) => {
                let pages_count = self.pages_count;
                match dir {
                    CycleDir::Previous => self.go_to_page(0, hub, rq, context),
                    CycleDir::Next => {
                        self.go_to_page(pages_count.saturating_sub(1), hub, rq, context)
                    }
                }
                true
            }
            Event::Page(dir) => {
                self.go_to_neighbor(dir, hub, rq, context);
                true
            }
            Event::Device(DeviceEvent::Button {
                code: ButtonCode::Backward,
                status: ButtonStatus::Pressed,
                ..
            }) => {
                self.go_to_neighbor(CycleDir::Previous, hub, rq, context);
                true
            }
            Event::Device(DeviceEvent::Button {
                code: ButtonCode::Forward,
                status: ButtonStatus::Pressed,
                ..
            }) => {
                self.go_to_neighbor(CycleDir::Next, hub, rq, context);
                true
            }
            Event::ToggleFrontlight => {
                self.update_frontlight_icon(rq, context);
                true
            }
            Event::Reseed => {
                self.reseed(hub, rq, context);
                true
            }
            _ => false,
        }
    }

    fn render(&self, _fb: &mut dyn Framebuffer, _rect: Rectangle, _fonts: &mut Fonts) {}

    fn resize(&mut self, rect: Rectangle, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        let dpi = CURRENT_DEVICE.dpi;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (small_thickness, big_thickness) = halves(thickness);
        let (small_height, big_height) = (
            scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32,
            scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32,
        );

        self.children.retain(|child| !child.is::<Menu>());

        // Top bar.
        let top_bar_rect = rect![
            rect.min.x,
            rect.min.y,
            rect.max.x,
            rect.min.y + small_height - small_thickness
        ];
        self.children[0].resize(top_bar_rect, hub, rq, context);

        let separator_rect = rect![
            rect.min.x,
            rect.min.y + small_height - small_thickness,
            rect.max.x,
            rect.min.y + small_height + big_thickness
        ];
        self.children[1].resize(separator_rect, hub, rq, context);

        let mut shelf_min_y = rect.min.y + small_height + big_thickness;
        let mut index = 2;

        // Navigation bar.
        if context.settings.home.navigation_bar {
            let count = if self.children[self.shelf_index + 2].is::<SearchBar>() {
                2
            } else {
                1
            };
            let nav_bar = self.children[index].as_mut().expect_mut::<NavigationBar>();
            let (_, dirs) = context.library.list(&self.current_directory, None, true);
            nav_bar.clear();
            nav_bar.resize(
                rect![
                    rect.min.x,
                    shelf_min_y,
                    rect.max.x,
                    shelf_min_y + small_height - thickness
                ],
                hub,
                rq,
                context,
            );
            nav_bar.vertical_limit =
                rect.max.y - count * small_height - big_height - small_thickness;
            nav_bar.set_path(
                &self.current_directory,
                &dirs,
                &mut RenderQueue::new(),
                context,
            );
            shelf_min_y += nav_bar.rect().height() as i32;
            index += 1;

            self.children[index].resize(
                rect![rect.min.x, shelf_min_y, rect.max.x, shelf_min_y + thickness],
                hub,
                rq,
                context,
            );
            shelf_min_y += thickness;
        }

        // Bottom bar.
        let bottom_bar_index =
            rlocate::<BottomBar>(self).expect("the home screen always has its bottom bar");
        index = bottom_bar_index;

        let separator_rect = rect![
            rect.min.x,
            rect.max.y - small_height - small_thickness,
            rect.max.x,
            rect.max.y - small_height + big_thickness
        ];
        self.children[index - 1].resize(separator_rect, hub, rq, context);

        let bottom_bar_rect = rect![
            rect.min.x,
            rect.max.y - small_height + big_thickness,
            rect.max.x,
            rect.max.y
        ];
        self.children[index].resize(bottom_bar_rect, hub, rq, context);

        let mut shelf_max_y = rect.max.y - small_height - small_thickness;

        if index - self.shelf_index > 2 {
            index -= 2;
            // Keyboard.
            if self.children[index].is::<Keyboard>() {
                let kb_rect = rect![
                    rect.min.x,
                    rect.max.y - (small_height + 3 * big_height) as i32 + big_thickness,
                    rect.max.x,
                    rect.max.y - small_height - small_thickness
                ];
                self.children[index].resize(kb_rect, hub, rq, context);
                let s_max_y = self.children[index].rect().min.y;
                self.children[index - 1].resize(
                    rect![rect.min.x, s_max_y - thickness, rect.max.x, s_max_y],
                    hub,
                    rq,
                    context,
                );
                index -= 2;
            }
            // Search bar.
            if self.children[index].is::<SearchBar>() {
                let sp_rect = *self.children[index + 1].rect() - pt!(0, small_height);
                self.children[index].resize(
                    rect![
                        rect.min.x,
                        sp_rect.max.y,
                        rect.max.x,
                        sp_rect.max.y + small_height - thickness
                    ],
                    hub,
                    rq,
                    context,
                );
                self.children[index - 1].resize(sp_rect, hub, rq, context);
                shelf_max_y -= small_height;
            }
        }

        // Shelf.
        let shelf_rect = rect![rect.min.x, shelf_min_y, rect.max.x, shelf_max_y];
        self.children[self.shelf_index].resize(shelf_rect, hub, rq, context);

        self.update_shelf(true, hub, &mut RenderQueue::new(), context);
        self.update_bottom_bar(&mut RenderQueue::new(), context);

        // Floating windows.
        for i in bottom_bar_index + 1..self.children.len() {
            self.children[i].resize(rect, hub, rq, context);
        }

        self.rect = rect;
        rq.add(RenderData::new(self.id, self.rect, UpdateMode::Full));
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

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

/// `name`, its middle replaced by "…" until it `fits`: the end tells the volumes of a series apart.
fn cut_middle(name: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    if fits(name) {
        return name.to_string();
    }
    let chars: Vec<char> = name.chars().collect();
    (1..chars.len())
        .rev()
        .map(|kept| {
            let head: String = chars[..kept / 2].iter().collect();
            let tail: String = chars[chars.len() - (kept - kept / 2)..]
                .iter()
                .skip_while(|c| is_combining_mark(**c))
                .collect();
            format!("{head}…{tail}")
        })
        .find(|cut| fits(cut))
        .unwrap_or_else(|| "…".to_string())
}

/// The entries of a book's menu that leave for other books.
fn navigation_entries(home: &Path, info: &Info, synced: bool) -> Vec<EntryKind> {
    let mut entries = Vec::new();

    if let Some(parent) = info.file.path.parent().filter(|_| !synced) {
        entries.push(EntryKind::Command(
            "Ouvrir le dossier".to_string(),
            EntryId::SelectDirectory(home.join(parent)),
        ));
    }

    if !info.author.is_empty() {
        entries.push(EntryKind::Command(
            "Rechercher l'auteur".to_string(),
            EntryId::SearchAuthor(info.author.clone()),
        ));
    }

    entries
}

/// "Read" and "unread", without the one the book already is.
fn mark_entries(path: &Path, status: SimpleStatus) -> Vec<EntryKind> {
    [
        ("Marquer comme lu", SimpleStatus::Finished),
        ("Marquer comme non lu", SimpleStatus::New),
    ]
    .into_iter()
    .filter(|&(_, mark)| mark != status)
    .map(|(label, mark)| {
        EntryKind::Command(
            label.to_string(),
            EntryId::SetStatus(path.to_path_buf(), mark),
        )
    })
    .collect()
}

/// The entries of a book's menu that act on its file. `synced`: reader-hub manages it. Removed or
/// renamed (the sync knows it by its file name), such a book comes back at the next sync without its
/// reading state, and is then reported unread, which resets it on the other e-readers too.
fn file_entries(path: &Path, synced: bool) -> Vec<EntryKind> {
    if synced {
        return Vec::new();
    }
    vec![
        EntryKind::Command("Renommer".to_string(), EntryId::Rename(path.to_path_buf())),
        EntryKind::Command("Supprimer".to_string(), EntryId::Remove(path.to_path_buf())),
    ]
}

/// What the shelf says when `books` is empty.
fn empty_text(library: &Library, books: &[Info], dir: &Path, searching: bool) -> &'static str {
    // Telling why lists the library again.
    if !books.is_empty() {
        ""
    } else if searching {
        "Aucun document ne correspond à cette recherche"
    } else if dir != library.home && library.list(dir, None, true).1.is_empty() {
        "Aucun document de cette collection sur la liseuse"
    } else {
        "Aucun document sur la liseuse"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_in_its_middle() {
        let fits = |name: &str| name.chars().count() <= 20;
        assert_eq!(cut_middle("Court.epub", fits), "Court.epub");
        assert_eq!(
            cut_middle("Une très longue série - Tome 01.epub", fits),
            "Une très …me 01.epub"
        );
        // Accents written apart from their letter, then signs of several bytes.
        let decomposed = "e\u{301}".repeat(30);
        let cut = cut_middle(&decomposed, fits);
        assert!(
            cut.chars().count() <= 20 && !cut.contains("…\u{301}"),
            "{cut}"
        );
        assert_eq!(cut_middle(&"漫".repeat(30), fits).chars().count(), 20);
        assert_eq!(cut_middle("abc", |_| false), "…");
    }

    fn labels(synced: bool) -> Vec<String> {
        file_entries(Path::new("book.epub"), synced)
            .into_iter()
            .map(|entry| match entry {
                EntryKind::Command(label, _) => label,
                other => panic!("unexpected entry {other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_book_is_offered_the_marks_it_does_not_have() {
        for (status, read, unread) in [
            (SimpleStatus::New, true, false),
            (SimpleStatus::Reading, true, true),
            (SimpleStatus::Finished, false, true),
        ] {
            let labels: Vec<String> = mark_entries(Path::new("book.epub"), status)
                .iter()
                .map(|entry| entry.text().to_string())
                .collect();
            let has = |label: &str| labels.iter().any(|l| l == label);
            assert_eq!(has("Marquer comme lu"), read, "{status:?}");
            assert_eq!(has("Marquer comme non lu"), unread, "{status:?}");
        }
    }

    // Synced books are all in one folder: opening it leaves the collection for every book.
    #[test]
    fn a_synced_book_has_no_folder_to_open() {
        let mut info = Info::default();
        info.file.path = "book.epub".into();
        info.author = "Ann".to_string();
        let labels = |synced| -> Vec<String> {
            navigation_entries(Path::new("/library"), &info, synced)
                .iter()
                .map(|entry| entry.text().to_string())
                .collect()
        };
        assert_eq!(labels(true), ["Rechercher l'auteur"]);
        assert_eq!(labels(false), ["Ouvrir le dossier", "Rechercher l'auteur"]);
    }

    #[test]
    fn a_synced_book_cannot_leave_the_library_from_its_menu() {
        assert!(labels(true).is_empty());
    }

    #[test]
    fn another_book_can_be_renamed_and_removed() {
        assert_eq!(labels(false), ["Renommer", "Supprimer"]);
    }
}
