use super::layout_panel::LayoutPanel;
use super::layout_setting::{LayoutSetting, Stepper};
use super::Reader;
use crate::color::BLACK;
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::{relayout_position, Location};
use crate::font::family_names;
use crate::framebuffer::UpdateMode;
use crate::geom::Rectangle;
use crate::helpers::save_toml;
use crate::metadata::TextAlign;
use crate::settings::DEFAULT_FONT_FAMILY;
use crate::settings::SETTINGS_PATH;
use crate::unit::scale_by_dpi;
use crate::view::common::locate_by_id;
use crate::view::filler::Filler;
use crate::view::keyboard::Keyboard;
use crate::view::menu::{Menu, MenuKind};
use crate::view::named_input::NamedInput;
use crate::view::{Bus, Event, Hub, RenderData, RenderQueue, View};
use crate::view::{EntryId, EntryKind, ViewId};
use crate::view::{BIG_BAR_HEIGHT, THICKNESS_MEDIUM};

impl Reader {
    pub(super) fn toggle_layout_panel(
        &mut self,
        open: bool,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::LayoutPanel) {
            if open {
                return;
            }
            self.close_layout_value(rq, context);
            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
            // A list of the panel has nothing to stay over.
            self.toggle_font_family_menu(Rectangle::default(), Some(false), rq, context);
            self.toggle_text_align_menu(Rectangle::default(), Some(false), rq, context);
            if let Err(error) = save_toml(&context.settings, SETTINGS_PATH) {
                eprintln!("Can't save the settings: {:#}.", error);
                context
                    .notices
                    .push("Réglages non enregistrés.".to_string());
            }
        } else if open {
            self.toggle_bars(Some(false), hub, rq, context);
            // The page shown now is the one every change of the panel comes back to.
            self.relayout_anchor = None;
            let rect = LayoutPanel::rect_in(self.rect);
            let panel = LayoutPanel::new(rect, &context.settings.reader, context);
            rq.add(RenderData::new(panel.id(), *panel.rect(), UpdateMode::Gui));
            self.children.push(Box::new(panel) as Box<dyn View>);
        }
    }

    /// The entry of a value of the layout panel, over that panel with its own keyboard: the one
    /// of `toggle_keyboard` goes below the views and moves the bars.
    pub(super) fn open_layout_value(
        &mut self,
        stepper: Stepper,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if locate_by_id(self, ViewId::LayoutValue).is_some() {
            return;
        }
        let dpi = CURRENT_DEVICE.dpi;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let height = 3 * scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32;
        let mut kb_rect = rect![
            self.rect.min.x,
            self.rect.max.y - height,
            self.rect.max.x,
            self.rect.max.y
        ];
        // The numeric keys of other layouts have no decimal comma, point or minus sign.
        let keyboard = Keyboard::with_layout(&mut kb_rect, "English", true, context);
        let separator = Filler::new(
            rect![
                self.rect.min.x,
                kb_rect.min.y - thickness,
                self.rect.max.x,
                kb_rect.min.y
            ],
            BLACK,
        );
        let input_id = ViewId::LayoutValueInput(stepper);
        let mut input = NamedInput::new(
            stepper.label().to_string(),
            ViewId::LayoutValue,
            input_id,
            4,
            context,
        );
        // Focused at once, not through the hub: the input may be closed before the hub is read.
        self.focus = Some(input_id);
        crate::view::handle_event(
            &mut input,
            &Event::Focus(self.focus),
            hub,
            &mut Bus::new(),
            rq,
            context,
        );

        let children: [Box<dyn View>; 3] =
            [Box::new(separator), Box::new(keyboard), Box::new(input)];
        for child in children {
            rq.add(RenderData::new(child.id(), *child.rect(), UpdateMode::Gui));
            self.children.push(child);
        }
    }

    pub(super) fn close_layout_value(&mut self, rq: &mut RenderQueue, context: &mut Context) {
        let Some(index) = locate_by_id(self, ViewId::LayoutValue) else {
            return;
        };
        // The separator, the keyboard below it, then the input.
        let mut keyboard = *self.child(index - 2).rect();
        keyboard.absorb(self.child(index - 1).rect());
        rq.add(RenderData::uncover(keyboard));
        rq.add(RenderData::uncover(*self.child(index).rect()));
        self.children.drain(index - 2..=index);
        context.kb_rect = Rectangle::default();
        // Not sent through the hub: going to sleep, the sleep screen takes what comes from there.
        self.focus = None;
    }

    /// Writes one of the settings common to all books and lays the open book out again.
    pub(super) fn apply_layout(
        &mut self,
        setting: LayoutSetting,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        let settings = &mut context.settings.reader;
        match setting {
            LayoutSetting::FontSize(size) => settings.font_size = size,
            LayoutSetting::LineHeight(line_height) => settings.line_height = line_height,
            LayoutSetting::MarginWidth(width) => settings.margin_width = width,
            LayoutSetting::FontWeight(weight) => settings.font_weight = weight,
            LayoutSetting::FontFamily(ref family) => settings.font_family = family.clone(),
            LayoutSetting::TextAlign(text_align) => settings.text_align = text_align,
            LayoutSetting::BookStyle(on) => settings.ignore_document_css = !on,
        }

        {
            // Waits for a neighbour being prefetched: the tap must not be lost.
            let mut doc = self.doc.lock().unwrap();
            let settings = &context.settings.reader;
            match setting {
                LayoutSetting::FontSize(size) => {
                    doc.layout(
                        self.rect.width(),
                        self.rect.height(),
                        size,
                        CURRENT_DEVICE.dpi,
                    );
                    self.font_size = size;
                }
                LayoutSetting::LineHeight(line_height) => doc.set_line_height(line_height),
                LayoutSetting::MarginWidth(width) => {
                    self.margin_applied = true;
                    doc.set_margin_width(width, self.synthetic && self.progress_bar.enabled);
                }
                LayoutSetting::FontWeight(weight) => doc.set_font_weight(weight),
                LayoutSetting::FontFamily(ref family) => {
                    let path = if family == DEFAULT_FONT_FAMILY {
                        "fonts"
                    } else {
                        &settings.font_path
                    };
                    doc.set_font_family(family, path);
                }
                LayoutSetting::TextAlign(text_align) => doc.set_text_align(text_align),
                LayoutSetting::BookStyle(on) => doc.set_ignore_document_css(!on),
            }

            if super::loading::likely_slow(doc.pending_layout_bytes(
                Location::Exact(self.current_page),
                &[],
                0,
            )) {
                super::loading::show(context);
                self.loading_indicator_shown.set(true);
            }

            let (page, anchor) = relayout_position(
                &mut **doc,
                self.current_page,
                self.pages_count,
                self.relayout_anchor,
            );
            self.current_page = page;
            self.relayout_anchor = anchor;
            self.pages_count = doc.pages_count();
        }

        self.cache.clear();
        self.text.clear();
        self.update(Some(UpdateMode::Partial), hub, rq, context);
        self.update_bottom_bar(rq);
        if let Some(panel) = self
            .children
            .iter_mut()
            .find_map(|c| c.downcast_mut::<LayoutPanel>())
        {
            panel.update(&context.settings.reader, rq);
        }
    }

    pub(super) fn toggle_font_family_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::FontFamilyMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }

            let mut families = family_names(&context.settings.reader.font_path)
                .map_err(|e| eprintln!("Can't get family names: {:#}.", e))
                .unwrap_or_default();
            families.insert(DEFAULT_FONT_FAMILY.to_string());
            let current_family = &context.settings.reader.font_family;
            let entries: Vec<EntryKind> = families
                .iter()
                .map(|f| {
                    EntryKind::RadioButton(
                        f.clone(),
                        EntryId::SetFontFamily(f.clone()),
                        f == current_family,
                    )
                })
                .collect();
            let font_family_menu = Menu::new(
                rect,
                ViewId::FontFamilyMenu,
                MenuKind::Contextual,
                entries,
                context,
            );
            rq.add(RenderData::new(
                font_family_menu.id(),
                *font_family_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children
                .push(Box::new(font_family_menu) as Box<dyn View>);
        }
    }

    pub(super) fn toggle_text_align_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::TextAlignMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::uncover(*self.child(index).rect()));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }

            let text_align = context.settings.reader.text_align;
            let choices = [
                TextAlign::Justify,
                TextAlign::Left,
                TextAlign::Right,
                TextAlign::Center,
            ];
            let entries: Vec<EntryKind> = choices
                .iter()
                .map(|v| {
                    EntryKind::RadioButton(
                        v.label().to_string(),
                        EntryId::SetTextAlign(*v),
                        text_align == *v,
                    )
                })
                .collect();
            let text_align_menu = Menu::new(
                rect,
                ViewId::TextAlignMenu,
                MenuKind::Contextual,
                entries,
                context,
            );
            rq.add(RenderData::new(
                text_align_menu.id(),
                *text_align_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children
                .push(Box::new(text_align_menu) as Box<dyn View>);
        }
    }
}
