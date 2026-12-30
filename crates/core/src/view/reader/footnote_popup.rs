//! A footnote shown in a bordered window at the bottom of the reader, paged by swipes and
//! page buttons.

use crate::color::{BLACK, TEXT_NORMAL, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::html::engine::book_margin_px;
use crate::document::html::HtmlDocument;
use crate::document::{BoundedText, Document, FootnoteContent, Location};
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, Pixmap, UpdateMode};
use crate::geom::{BorderSpec, Dir, Edge, Point, Rectangle};
use crate::gesture::GestureEvent;
use crate::input::{ButtonCode, ButtonStatus, DeviceEvent};
use crate::settings::DEFAULT_FONT_FAMILY;
use crate::unit::scale_by_dpi;
use crate::view::{
    Bus, Event, Hub, Id, RenderData, RenderQueue, View, ViewId, ID_FEEDER, THICKNESS_MEDIUM,
};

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
        if page + 1 < pages {
            ButtonAction::Page(page + 1)
        } else {
            ButtonAction::Close
        }
    } else if page > 0 {
        ButtonAction::Page(page - 1)
    } else {
        ButtonAction::Nothing
    }
}

const NO_TEXT_HTML: &str = "<html><body><p>Cette note n'a pas de texte.</p></body></html>";
/// The href of the « Voir l'image » link added to the note's text; nothing in a book produces it.
const IMAGE_LINK_HREF: &str = "plato-note-image:open";
const IMAGE_LINK_LABEL: &str = "Voir l'image";

/// `html` with a last paragraph holding the « Voir l'image » link.
fn with_image_link(html: &str) -> String {
    let paragraph = format!(r#"<p><a href="{IMAGE_LINK_HREF}">{IMAGE_LINK_LABEL}</a></p>"#);
    match html.rfind("</body>") {
        Some(end) => format!("{}{}{}", &html[..end], paragraph, &html[end..]),
        None => format!("{html}{paragraph}"),
    }
}

/// The point of the laid-out page that `pt` on the screen shows, for a window at `window` whose
/// text starts `margin` inside it and whose first `top` rows of the page are cut off.
fn page_point(pt: Point, window: Rectangle, margin: i32, top: i32) -> Point {
    pt - window.min - pt!(margin, margin) + pt!(0, top)
}

/// Whether `pt`, a point of the page, falls on the « Voir l'image » link among `links`.
fn on_image_link(links: &[BoundedText], pt: Point) -> bool {
    links
        .iter()
        .any(|l| l.text == IMAGE_LINK_HREF && l.rect.to_rect().includes(pt))
}

/// What the window takes from the reader to lay the text out like the book's.
pub struct NoteStyle<'a> {
    pub font_size: f32,
    pub font_family: &'a str,
    pub font_weight: f32,
    /// In millimetres.
    pub margin_width: i32,
}

/// The window's rectangle: at the bottom of `reader_rect`, tall enough for `content_height`
/// plus a margin on each side, but at most `MAX_HEIGHT_RATIO` of the reader's height.
fn popup_rect(reader_rect: Rectangle, content_height: i32, margin: i32) -> Rectangle {
    let cap = (reader_rect.height() as f32 * MAX_HEIGHT_RATIO) as i32;
    let height = (content_height + 2 * margin).min(cap);
    rect![
        reader_rect.min.x,
        reader_rect.max.y - height,
        reader_rect.max.x,
        reader_rect.max.y
    ]
}

/// The height to fit the window to: the text's on a one-page note, else all there is, since a
/// later page may reach lower than the first.
fn fitted_height(pages: usize, first_page_height: i32, max_height: i32) -> i32 {
    if pages > 1 {
        max_height
    } else {
        first_page_height
    }
}

/// The bottom of the lowest word of the first page, or `None` if that page has no word.
fn first_page_content_height(doc: &mut HtmlDocument) -> Option<i32> {
    let (words, _) = doc.words(Location::Exact(0))?;
    words
        .iter()
        .map(|w| w.rect.max.y)
        .reduce(f32::max)
        .map(|y| y.ceil() as i32)
}

/// The first and one-past-last rows of `pixmap` that hold ink (a sample below 255).
fn ink_rows(pixmap: &Pixmap) -> Option<(i32, i32)> {
    let stride = pixmap.width as usize * pixmap.samples;
    let inked = |y: &usize| {
        pixmap.data[y * stride..(y + 1) * stride]
            .iter()
            .any(|&v| v < 255)
    };
    let top = (0..pixmap.height as usize).find(inked)?;
    let bottom = (0..pixmap.height as usize).rev().find(inked)?;
    Some((top as i32, bottom as i32 + 1))
}

/// The rows of page 0 to show, from the first to one past the last that holds ink, with the
/// pixmap they come from. The engine adds the top margin of the first paragraph above the text,
/// and `words_bottom` ignores ink that goes below the font's descender.
fn shown_rows(doc: &mut HtmlDocument, words_bottom: i32) -> Option<(Pixmap, i32, i32)> {
    let (pixmap, _) = doc.pixmap(Location::Exact(0), 1.0, CURRENT_DEVICE.color_samples())?;
    let (top, bottom) = ink_rows(&pixmap).unwrap_or((0, words_bottom));
    Some((pixmap, top, bottom))
}

/// The horizontal margin to give the engine so that the note's text lines up with the book's,
/// whose margin is `reader_margin` pixels, inside a window that already insets it by `margin`.
fn text_inset(reader_margin: i32, margin: i32) -> i32 {
    (reader_margin - margin).max(0)
}

/// `html` laid out in `dims` with the reader's font and a text inset that lines it up with the
/// book's, in a window whose border and padding take `window_margin`.
fn laid_out_note(
    html: &str,
    style: &NoteStyle,
    dims: (u32, u32),
    window_margin: i32,
    context: &Context,
) -> HtmlDocument {
    let dpi = CURRENT_DEVICE.dpi;
    let mut doc = note_document(html);
    if style.font_family != DEFAULT_FONT_FAMILY {
        doc.set_font_family(style.font_family, &context.settings.reader.font_path);
    }
    doc.set_font_weight(style.font_weight);
    let inset = text_inset(book_margin_px(style.margin_width, dpi), window_margin);
    doc.set_margin(&Edge {
        top: 0,
        right: inset,
        bottom: 0,
        left: inset,
    });
    doc.layout(dims.0, dims.1, style.font_size, dpi);
    doc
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
    /// First row of `pixmap` to show on page 0.
    top: i32,
    /// The archive path of the note's image, opened by the link at the end of the text.
    image: Option<String>,
}

impl FootnotePopup {
    /// `None` if the note has neither text nor image. A note with an image and no text shows a
    /// sentence saying so, and every note with an image ends with a « Voir l'image » link.
    pub fn new(
        reader_rect: Rectangle,
        note: &FootnoteContent,
        style: &NoteStyle,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> Option<FootnotePopup> {
        let dpi = CURRENT_DEVICE.dpi;
        let border = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let margin = border + scale_by_dpi(PADDING, dpi) as i32;
        let max_height = (reader_rect.height() as f32 * MAX_HEIGHT_RATIO) as i32;

        // The « n/N » indicator sits in a band under the text.
        let band = font_from_style(&mut context.fonts, &NORMAL_STYLE, dpi).line_height();

        let width = (reader_rect.width() as i32 - 2 * margin).max(1) as u32;
        let height = (max_height - 2 * margin - band).max(1) as u32;
        let mut doc = laid_out_note(&note.html, style, (width, height), margin, context);
        let has_text = first_page_content_height(&mut doc).is_some();
        if note.image.is_some() {
            let html = if has_text {
                note.html.as_str()
            } else {
                NO_TEXT_HTML
            };
            doc = laid_out_note(
                &with_image_link(html),
                style,
                (width, height),
                margin,
                context,
            );
        } else if !has_text {
            return None;
        }
        let words_bottom = first_page_content_height(&mut doc)?;
        let (pixmap, ink_top, ink_bottom) = shown_rows(&mut doc, words_bottom)?;
        let content_height = ink_bottom - ink_top;

        let mut pages = vec![doc.resolve_location(Location::Exact(0))?];
        while let Some(next) = doc.resolve_location(Location::Next(*pages.last()?)) {
            pages.push(next);
        }

        let rect = popup_rect(
            reader_rect,
            fitted_height(pages.len(), content_height, max_height),
            margin,
        );
        eprintln!("Note : {} {} pt poids {}, mots ..{}, encre {}..{}, rognage {}..{}, pixmap {}x{}, fenêtre {:?}, hauteur utile {}, {} pages.",
                  style.font_family, style.font_size, style.font_weight, words_bottom, ink_top, ink_bottom,
                  ink_top, ink_top + rect.height() as i32 - 2 * margin, pixmap.width, pixmap.height,
                  rect, rect.height() as i32 - 2 * margin, pages.len());
        let id = ID_FEEDER.next();
        rq.add(RenderData::new(id, rect, UpdateMode::Gui));
        Some(FootnotePopup {
            id,
            rect,
            children: Vec::new(),
            doc,
            pages,
            page: 0,
            margin,
            pixmap,
            top: ink_top,
            image: note.image.clone(),
        })
    }

    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    fn on_image_link(&mut self, pt: Point) -> bool {
        let top = if self.page == 0 { self.top } else { 0 };
        let pt = page_point(pt, self.rect, self.margin, top);
        self.doc
            .links(Location::Exact(self.pages[self.page]))
            .is_some_and(|(links, _)| on_image_link(&links, pt))
    }

    fn go_to(&mut self, page: usize, rq: &mut RenderQueue) {
        if let Some((pixmap, _)) = self.doc.pixmap(
            Location::Exact(self.pages[page]),
            1.0,
            CURRENT_DEVICE.color_samples(),
        ) {
            self.pixmap = pixmap;
            self.page = page;
            rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
        }
    }
}

impl View for FootnotePopup {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        bus: &mut Bus,
        rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        match *evt {
            Event::Gesture(GestureEvent::Tap(pt)) => {
                if let Some(path) = self.image.clone().filter(|_| self.on_image_link(pt)) {
                    bus.push_back(Event::OpenNoteImage(path));
                } else if !self.rect.includes(pt) {
                    hub.send(Event::Close(ViewId::FootnotePopup)).ok();
                }
            }
            Event::Gesture(GestureEvent::Swipe { dir, start, .. }) if self.rect.includes(start) => {
                match dir {
                    Dir::North if self.page + 1 < self.pages.len() => self.go_to(self.page + 1, rq),
                    Dir::South if self.page > 0 => self.go_to(self.page - 1, rq),
                    _ => (),
                }
            }
            Event::Device(DeviceEvent::Button {
                code: code @ (ButtonCode::Forward | ButtonCode::Backward),
                status: ButtonStatus::Released,
                ..
            }) => match button_action(self.page, self.pages.len(), code == ButtonCode::Forward) {
                ButtonAction::Page(page) => self.go_to(page, rq),
                ButtonAction::Close => {
                    hub.send(Event::Close(ViewId::FootnotePopup)).ok();
                }
                ButtonAction::Nothing => (),
            },
            _ => (),
        }
        matches!(
            evt,
            Event::Gesture(..)
                | Event::Device(DeviceEvent::Finger { .. } | DeviceEvent::Button { .. })
        )
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        fb.draw_rectangle(&self.rect, WHITE);
        let border = scale_by_dpi(THICKNESS_MEDIUM, CURRENT_DEVICE.dpi) as u16;
        fb.draw_rectangle_outline(
            &self.rect,
            &BorderSpec {
                thickness: border,
                color: BLACK,
            },
        );

        let origin = self.rect.min + pt!(self.margin, self.margin);
        let inner_height = (self.rect.height() as i32 - 2 * self.margin).max(0);
        let top = if self.page == 0 { self.top } else { 0 };
        let frame = rect![
            0,
            top,
            self.pixmap.width as i32,
            (self.pixmap.height as i32).min(top + inner_height)
        ];
        fb.draw_framed_pixmap(&self.pixmap, &frame, origin);

        let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
        let y = self.rect.max.y - self.margin - font.descender().abs();
        if self.pages.len() > 1 {
            let plan = font.plan(
                &format!("{}/{}", self.page + 1, self.pages.len()),
                None,
                None,
            );
            let x = self.rect.max.x - border as i32 - plan.width - self.margin / 2;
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
    use crate::settings::DEFAULT_MARGIN_WIDTH;
    use crate::unit::mm_to_px;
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
        let sheet = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(doc.viewer_stylesheet());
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

    #[test]
    fn window_shows_all_the_ink_and_no_blank_line_above() {
        let mut doc = note_document(
            r#"<html><body><aside epub:type="footnote"><p>Lire <i>Chaos sous la montagne</i>, roman, gigue ça.</p></aside></body></html>"#,
        );
        doc.set_viewer_stylesheet(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../css/html.css"));
        doc.load_test_fonts();
        doc.set_font_weight(3.0);
        doc.layout(1236, 604, 11.0, 300);
        let (pixmap, _) = doc.pixmap(Location::Exact(0), 1.0, 1).unwrap();
        let (ink_top, ink_bottom) = ink_rows(&pixmap).unwrap();
        let words_bottom = first_page_content_height(&mut doc).unwrap();
        let (_, top, bottom) = shown_rows(&mut doc, words_bottom).unwrap();
        assert!(
            ink_top - top <= 12,
            "blank band above the text: {} rows",
            ink_top - top
        );
        assert!(
            ink_bottom <= bottom,
            "ink cut at the bottom: {} rows",
            ink_bottom - bottom
        );
    }

    #[test]
    fn the_link_is_the_last_paragraph_of_the_note() {
        let full = with_image_link("<html><body><p>Une note.</p></body></html>");
        assert!(
            full.contains(
                "<p>Une note.</p><p><a href=\"plato-note-image:open\">Voir l'image</a></p></body>"
            ),
            "{full}"
        );
        let fragment = with_image_link("<p>Une note.</p>");
        assert!(
            fragment.ends_with("<p><a href=\"plato-note-image:open\">Voir l'image</a></p>"),
            "{fragment}"
        );
    }

    #[test]
    fn the_laid_out_link_is_found_and_only_it_opens_the_image() {
        let mut doc = laid_out(&with_image_link(
            "<html><body><p>Une note.</p></body></html>",
        ));
        let (links, _) = doc.links(Location::Exact(0)).unwrap();
        let link = links
            .iter()
            .find(|l| l.text == IMAGE_LINK_HREF)
            .expect("no image link");
        let inside = link.rect.to_rect().center();
        assert!(on_image_link(&links, inside));
        assert!(!on_image_link(&links, pt!(inside.x, inside.y + 300)));
        let (words, _) = doc.words(Location::Exact(0)).unwrap();
        assert!(words.iter().any(|w| w.text == "Une"));
        assert!(!on_image_link(&links, words[0].rect.to_rect().center()));
    }

    #[test]
    fn a_tap_on_the_screen_maps_to_the_page_inside_the_window_margin_and_crop() {
        let window = rect![0, 1000, 1000, 1400];
        assert_eq!(page_point(pt!(50, 1100), window, 20, 0), pt!(30, 80));
        assert_eq!(page_point(pt!(50, 1100), window, 20, 15), pt!(30, 95));
    }

    #[test]
    fn default_margin_is_the_one_the_engine_computes_at_300_dpi() {
        assert_eq!(
            book_margin_px(DEFAULT_MARGIN_WIDTH, 265),
            book_margin_px(DEFAULT_MARGIN_WIDTH, 300)
        );
        assert_eq!(book_margin_px(10, 265), mm_to_px(10.0, 265).round() as i32);
    }

    #[test]
    fn text_lines_up_with_the_book_unless_the_window_insets_it_more() {
        assert_eq!(text_inset(60, 20), 40);
        assert_eq!(text_inset(10, 20), 0);
    }
}
