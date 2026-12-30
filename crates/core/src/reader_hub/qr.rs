//! A tapped web link: a full-screen overlay with its QR code, the URL under it and an
//! « Ajouter à Readeck » button.

use crate::color::{BLACK, TEXT_NORMAL, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::Rectangle;
use crate::gesture::GestureEvent;
use crate::input::{ButtonCode, ButtonStatus, DeviceEvent};
use crate::unit::scale_by_dpi;
use crate::view::button::Button;
use crate::view::{Bus, Event, Hub, Id, RenderData, RenderQueue, View, ViewId, ID_FEEDER};
use crate::view::{EntryId, BIG_BAR_HEIGHT};
use qrcode::{Color, EcLevel, QrCode};

/// The blank margin around the code, in modules, that the QR standard asks for.
const QUIET: i32 = 4;

/// The QR matrix of `url` at error correction level M: its side in modules, and its modules
/// row by row (true = dark).
fn matrix(url: &str) -> Option<(usize, Vec<bool>)> {
    let code = QrCode::with_error_correction_level(url, EcLevel::M).ok()?;
    let modules = code
        .to_colors()
        .into_iter()
        .map(|c| c == Color::Dark)
        .collect();
    Some((code.width(), modules))
}

/// Pixels per module, so that `side` modules and the quiet zone fit in `px`.
fn module_px(px: i32, side: usize) -> i32 {
    px / (side as i32 + 2 * QUIET)
}

/// Whether `evt` closes the overlay: the last event of a tap or of a page button press, so
/// that nothing of that touch or press is left to reach the view under it once it is gone.
/// The reader turns the page on `Released`; keys a touchscreen reports with its touches
/// reach views as `Raw` buttons, at the touch's start.
fn closes(evt: &Event) -> bool {
    matches!(
        evt,
        Event::Gesture(GestureEvent::Tap(..))
            | Event::Device(DeviceEvent::Button {
                code: ButtonCode::Backward | ButtonCode::Forward,
                status: ButtonStatus::Released,
                ..
            })
    )
}

/// The button at the bottom centre of `rect`, half its width, `height` tall, `height` above the
/// bottom edge.
fn button_rect(rect: Rectangle, height: i32) -> Rectangle {
    let width = rect.width() as i32 / 2;
    let x0 = rect.min.x + width / 2;
    rect![x0, rect.max.y - 2 * height, x0 + width, rect.max.y - height]
}

/// Covers the screen; a tap on the button saves the link to Readeck, a tap anywhere closes it.
pub struct QrOverlay {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    url: String,
    /// None if the URL is too long for a QR code: a message stands in its place.
    code: Option<(usize, Vec<bool>)>,
}

impl QrOverlay {
    pub fn new(rect: Rectangle, url: String, rq: &mut RenderQueue) -> QrOverlay {
        let code = matrix(&url);
        let id = ID_FEEDER.next();
        let height = scale_by_dpi(BIG_BAR_HEIGHT, CURRENT_DEVICE.dpi) as i32 / 2;
        let save = Button::new(
            button_rect(rect, height),
            Event::Select(EntryId::SaveToReadeck(url.clone())),
            "Ajouter à Readeck".to_string(),
        );
        rq.add(RenderData::new(id, rect, UpdateMode::Full));
        QrOverlay {
            id,
            rect,
            children: vec![Box::new(save) as Box<dyn View>],
            url,
            code,
        }
    }
}

impl View for QrOverlay {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        _bus: &mut Bus,
        _rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        // The button's tap reaches the overlay as its event, which the reader handles.
        if let Event::Select(EntryId::SaveToReadeck(_)) = evt {
            hub.send(Event::Close(ViewId::QrCode)).ok();
            return false;
        }
        if closes(evt) {
            hub.send(Event::Close(ViewId::QrCode)).ok();
        }
        matches!(
            evt,
            Event::Gesture(..)
                | Event::Device(DeviceEvent::Finger { .. } | DeviceEvent::Button { .. })
        )
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        fb.draw_rectangle(&self.rect, WHITE);
        let width = self.rect.width() as i32;
        let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
        let line_height = font.line_height();
        let (max_width, mut y) = if let Some((side, modules)) = &self.code {
            let side = *side;
            let m = module_px(width, side);
            // Centred in a full-width square at the top.
            let x0 = self.rect.min.x + (width - m * side as i32) / 2;
            let y0 = self.rect.min.y + (width - m * side as i32) / 2;
            for (i, _) in modules.iter().enumerate().filter(|(_, &dark)| dark) {
                let (x, y) = ((i % side) as i32, (i / side) as i32);
                fb.draw_rectangle(
                    &rect![x0 + x * m, y0 + y * m, x0 + (x + 1) * m, y0 + (y + 1) * m],
                    BLACK,
                );
            }
            (width - 2 * QUIET * m, self.rect.min.y + width + line_height)
        } else {
            let margin = font.em() as i32;
            let plan = font.plan("Lien trop long pour un QR code", None, None);
            let y = self.rect.min.y + 2 * line_height;
            font.render(
                fb,
                TEXT_NORMAL[1],
                &plan,
                pt!(self.rect.min.x + (width - plan.width) / 2, y),
            );
            (width - 2 * margin, y + 2 * line_height)
        };

        // The URL under it, cut into as many lines as fit above the button.
        let mut plan = font.plan(&self.url, None, None);
        let bottom = self.children[0].rect().min.y - line_height / 2;
        while y <= bottom {
            let rest = if plan.width > max_width {
                let (i, w) = font.cut_point(&plan, max_width);
                Some(plan.split_off(i.max(1), w))
            } else {
                None
            };
            let dx = (width - plan.width) / 2;
            font.render(fb, TEXT_NORMAL[1], &plan, pt!(self.rect.min.x + dx, y));
            let Some(rest) = rest else { break };
            plan = rest;
            y += line_height;
        }
    }

    // A view with children draws itself only if it is a background.
    fn is_background(&self) -> bool {
        true
    }

    fn view_id(&self) -> Option<ViewId> {
        Some(ViewId::QrCode)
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

    #[test]
    fn closes_at_the_end_of_a_tap_or_a_page_button_press_only() {
        let button = |code, status| {
            Event::Device(DeviceEvent::Button {
                time: 0.0,
                code,
                status,
            })
        };
        assert!(closes(&Event::Gesture(GestureEvent::Tap(pt!(1, 2)))));
        assert!(closes(&button(ButtonCode::Forward, ButtonStatus::Released)));
        assert!(closes(&button(
            ButtonCode::Backward,
            ButtonStatus::Released
        )));
        assert!(!closes(&button(ButtonCode::Forward, ButtonStatus::Pressed)));
        assert!(!closes(&button(
            ButtonCode::Raw(325),
            ButtonStatus::Pressed
        )));
        assert!(!closes(&button(
            ButtonCode::Raw(325),
            ButtonStatus::Released
        )));
    }

    #[test]
    fn button_sits_centred_one_height_above_the_bottom() {
        assert_eq!(
            button_rect(rect![0, 0, 1264, 1680], 80),
            rect![316, 1520, 948, 1600]
        );
    }

    #[test]
    fn known_url_matrix_and_module_size() {
        // 19 bytes: too long for version 1 at level M (14), so version 2: 25 modules a side.
        let (side, modules) = matrix("https://example.org").unwrap();
        assert_eq!(side, 25);
        assert_eq!(modules.len(), 25 * 25);
        // Finder pattern: top-left module dark.
        assert!(modules[0]);
        // 25 modules + a 4-module quiet zone on each side in 1264 px.
        assert_eq!(module_px(1264, 25), 38);
    }
}
