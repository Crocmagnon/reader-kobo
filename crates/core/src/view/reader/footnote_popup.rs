//! A footnote shown in a bordered window at the bottom of the reader, paged by swipes and
//! page buttons.

use crate::color::{BLACK, TEXT_NORMAL, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::html::HtmlDocument;
use crate::document::{Document, Location};
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, Pixmap, UpdateMode};
use crate::geom::{BorderSpec, Dir, Edge, Rectangle};
use crate::gesture::GestureEvent;
use crate::input::{ButtonCode, ButtonStatus, DeviceEvent};
use crate::settings::DEFAULT_FONT_FAMILY;
use crate::unit::scale_by_dpi;
use crate::view::{Bus, Event, Hub, Id, RenderData, RenderQueue, View, ViewId, ID_FEEDER, THICKNESS_MEDIUM};

/// Space between the border and the text, in pixels at 300 dpi.
const PADDING: f32 = 12.0;
/// The window never grows past this share of the reader's height.
const MAX_HEIGHT_RATIO: f32 = 0.4;

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
enum ButtonAction {
    Page(usize),
    Close,
    Nothing,
}

/// What a page button does on page `page` of `pages`: forward turns the page and closes on the
/// last one, backward turns back and does nothing on the first.
fn button_action(page: usize, pages: usize, forward: bool) -> ButtonAction {
    if forward {
        if page + 1 < pages { ButtonAction::Page(page + 1) } else { ButtonAction::Close }
    } else if page > 0 {
        ButtonAction::Page(page - 1)
    } else {
        ButtonAction::Nothing
    }
}

/// The window's rectangle: at the bottom of `reader_rect`, tall enough for `content_height`
/// plus a margin on each side, but at most `MAX_HEIGHT_RATIO` of the reader's height.
fn popup_rect(reader_rect: Rectangle, content_height: i32, margin: i32) -> Rectangle {
    let cap = (reader_rect.height() as f32 * MAX_HEIGHT_RATIO) as i32;
    let height = (content_height + 2 * margin).min(cap);
    rect![reader_rect.min.x, reader_rect.max.y - height, reader_rect.max.x, reader_rect.max.y]
}

/// The height to fit the window to: the text's on a one-page note, else all there is, since a
/// later page may reach lower than the first.
fn fitted_height(pages: usize, first_page_height: i32, max_height: i32) -> i32 {
    if pages > 1 { max_height } else { first_page_height }
}

/// The bottom of the lowest word of the first page, or `None` if that page has no word.
fn first_page_content_height(doc: &mut HtmlDocument) -> Option<i32> {
    let (words, _) = doc.words(Location::Exact(0))?;
    words.iter().map(|w| w.rect.max.y).reduce(f32::max).map(|y| y.ceil() as i32)
}

fn note_document(html: &str) -> HtmlDocument {
    let mut doc = HtmlDocument::new_from_memory(html);
    doc.set_margin(&Edge::uniform(0));
    doc
}

pub struct FootnotePopup {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    doc: HtmlDocument,
    /// Offset of the first word of each page.
    pages: Vec<usize>,
    page: usize,
    margin: i32,
    pixmap: Pixmap,
}

impl FootnotePopup {
    /// `None` if the note has no text to show (an image alone, nothing at all). The text takes
    /// the reader's effective font size, family and weight.
    pub fn new(reader_rect: Rectangle, html: &str, font_size: f32, font_family: &str, font_weight: f32, rq: &mut RenderQueue, context: &mut Context) -> Option<FootnotePopup> {
        let dpi = CURRENT_DEVICE.dpi;
        let border = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let margin = border + scale_by_dpi(PADDING, dpi) as i32;
        let max_height = (reader_rect.height() as f32 * MAX_HEIGHT_RATIO) as i32;

        // The « n/N » indicator sits in a band under the text.
        let band = font_from_style(&mut context.fonts, &NORMAL_STYLE, dpi).line_height();

        let mut doc = note_document(html);
        if font_family != DEFAULT_FONT_FAMILY {
            doc.set_font_family(font_family, &context.settings.reader.font_path);
        }
        doc.set_font_weight(font_weight);
        doc.layout((reader_rect.width() as i32 - 2 * margin).max(1) as u32,
                   (max_height - 2 * margin - band).max(1) as u32,
                   font_size, dpi);
        let content_height = first_page_content_height(&mut doc)?;

        let mut pages = vec![doc.resolve_location(Location::Exact(0))?];
        while let Some(next) = doc.resolve_location(Location::Next(*pages.last()?)) {
            pages.push(next);
        }

        let rect = popup_rect(reader_rect, fitted_height(pages.len(), content_height, max_height), margin);
        let (pixmap, _) = doc.pixmap(Location::Exact(pages[0]), 1.0, CURRENT_DEVICE.color_samples())?;
        let id = ID_FEEDER.next();
        rq.add(RenderData::new(id, rect, UpdateMode::Gui));
        Some(FootnotePopup { id, rect, children: Vec::new(), doc, pages, page: 0, margin, pixmap })
    }

    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    fn go_to(&mut self, page: usize, rq: &mut RenderQueue) {
        if let Some((pixmap, _)) = self.doc.pixmap(Location::Exact(self.pages[page]), 1.0, CURRENT_DEVICE.color_samples()) {
            self.pixmap = pixmap;
            self.page = page;
            rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
        }
    }
}

impl View for FootnotePopup {
    fn handle_event(&mut self, evt: &Event, hub: &Hub, _bus: &mut Bus, rq: &mut RenderQueue, _context: &mut Context) -> bool {
        match *evt {
            Event::Gesture(GestureEvent::Tap(pt)) => {
                if !self.rect.includes(pt) {
                    hub.send(Event::Close(ViewId::FootnotePopup)).ok();
                }
            },
            Event::Gesture(GestureEvent::Swipe { dir, start, .. }) if self.rect.includes(start) => {
                match dir {
                    Dir::North if self.page + 1 < self.pages.len() => self.go_to(self.page + 1, rq),
                    Dir::South if self.page > 0 => self.go_to(self.page - 1, rq),
                    _ => (),
                }
            },
            Event::Device(DeviceEvent::Button { code: code @ (ButtonCode::Forward | ButtonCode::Backward), status: ButtonStatus::Released, .. }) => {
                match button_action(self.page, self.pages.len(), code == ButtonCode::Forward) {
                    ButtonAction::Page(page) => self.go_to(page, rq),
                    ButtonAction::Close => { hub.send(Event::Close(ViewId::FootnotePopup)).ok(); },
                    ButtonAction::Nothing => (),
                }
            },
            _ => (),
        }
        matches!(evt, Event::Gesture(..) | Event::Device(DeviceEvent::Finger { .. } | DeviceEvent::Button { .. }))
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        fb.draw_rectangle(&self.rect, WHITE);
        let border = scale_by_dpi(THICKNESS_MEDIUM, CURRENT_DEVICE.dpi) as u16;
        fb.draw_rectangle_outline(&self.rect, &BorderSpec { thickness: border, color: BLACK });

        let origin = self.rect.min + pt!(self.margin, self.margin);
        let inner_height = (self.rect.height() as i32 - 2 * self.margin).max(0);
        let frame = rect![0, 0, self.pixmap.width as i32, (self.pixmap.height as i32).min(inner_height)];
        fb.draw_framed_pixmap(&self.pixmap, &frame, origin);

        if self.pages.len() > 1 {
            let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
            let plan = font.plan(&format!("{}/{}", self.page + 1, self.pages.len()), None, None);
            let x = self.rect.max.x - border as i32 - plan.width - self.margin / 2;
            let y = self.rect.max.y - self.margin - font.descender().abs();
            font.render(fb, TEXT_NORMAL[1], &plan, pt!(x, y));
        }
    }

    fn view_id(&self) -> Option<ViewId> {
        Some(ViewId::FootnotePopup)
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
    use super::*;
    use std::path::Path;

    #[test]
    fn short_note_fits_its_content() {
        let r = popup_rect(rect![0, 0, 1000, 1400], 100, 20);
        assert_eq!((r.min.y, r.max.y), (1400 - 140, 1400));
    }

    #[test]
    fn long_note_is_capped_at_forty_percent() {
        let r = popup_rect(rect![0, 0, 1000, 1400], 2000, 20);
        assert_eq!(r.height(), 560);
    }

    #[test]
    fn forward_on_last_page_closes_and_backward_on_first_does_nothing() {
        assert_eq!(button_action(0, 2, true), ButtonAction::Page(1));
        assert_eq!(button_action(1, 2, true), ButtonAction::Close);
        assert_eq!(button_action(0, 2, false), ButtonAction::Nothing);
        assert_eq!(button_action(1, 2, false), ButtonAction::Page(0));
    }

    #[test]
    fn a_multi_page_note_takes_the_full_height() {
        assert_eq!(fitted_height(1, 100, 560), 100);
        assert_eq!(fitted_height(2, 100, 560), 560);
    }

    #[test]
    fn note_keeps_the_styles_of_html_css() {
        let doc = note_document("<p>a <i>b</i></p>");
        let sheet = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(doc.viewer_stylesheet());
        let css = std::fs::read_to_string(sheet).unwrap();
        assert!(css.contains("font-style: italic"), "{css}");
    }

    fn laid_out(html: &str) -> HtmlDocument {
        let mut doc = HtmlDocument::new_from_memory(html);
        doc.load_test_fonts();
        doc.layout(600, 400, 10.0, 300);
        doc
    }

    #[test]
    fn note_without_text_gives_no_popup() {
        let mut empty = laid_out("<html><body><p></p></body></html>");
        assert_eq!(first_page_content_height(&mut empty), None);
        let mut text = laid_out("<html><body><p>Une note.</p></body></html>");
        assert!(first_page_content_height(&mut text).unwrap() > 0);
    }
}
