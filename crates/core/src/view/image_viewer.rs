use crate::color::WHITE;
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::pdf::PdfOpener;
use crate::document::{Document, Location};
use crate::font::Fonts;
use crate::framebuffer::{Framebuffer, Pixmap, UpdateMode};
use crate::geom::Rectangle;
use crate::gesture::GestureEvent;
use crate::input::{ButtonCode, ButtonStatus, DeviceEvent};
use crate::view::turn::{turned, Turn};
use crate::view::{Bus, Event, Hub, Id, RenderData, RenderQueue, View, ViewId, ID_FEEDER};

/// Whether `evt` closes the viewer: the last event of a tap, of a swipe or of a page
/// button press, so that nothing of it is left to reach the reader once the viewer is gone.
fn closes(evt: &Event) -> bool {
    matches!(
        evt,
        Event::Gesture(GestureEvent::Tap(..) | GestureEvent::Swipe { .. })
            | Event::Device(DeviceEvent::Button {
                code: ButtonCode::Backward | ButtonCode::Forward,
                status: ButtonStatus::Released,
                ..
            })
    )
}

/// An image of the book, as large as the screen allows, shown in the book's orientation and
/// turned as the gyroscope reports the device turning, within the rotation lock. The display
/// keeps its rotation while the image is shown, so the book is laid out again only once, on
/// closing, if the device was turned.
pub struct ImageViewer {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    path: String,
    data: Vec<u8>,
    // How the device is held, as the display rotation that would match it; the display
    // itself doesn't turn.
    rotation: i8,
    pixmap: Pixmap,
}

impl ImageViewer {
    /// None if the image can't be decoded.
    pub fn new(
        rect: Rectangle,
        path: String,
        data: Vec<u8>,
        rotation: i8,
        rq: &mut RenderQueue,
    ) -> Option<ImageViewer> {
        let pixmap = fit(&path, &data, rect, rotation, rotation)?;
        let id = ID_FEEDER.next();
        rq.add(RenderData::new(id, rect, UpdateMode::Full));
        Some(ImageViewer {
            id,
            rect,
            children: Vec::new(),
            path,
            data,
            rotation,
            pixmap,
        })
    }

    /// How the device is held, as a display rotation.
    pub fn rotation(&self) -> i8 {
        self.rotation
    }
}

/// The image scaled to fill as much of `rect` as it can when the device is held as it is
/// at display rotation `to`, drawn for a display at rotation `from`.
fn fit(path: &str, data: &[u8], rect: Rectangle, to: i8, from: i8) -> Option<Pixmap> {
    let turn = Turn::between(&CURRENT_DEVICE, to, from);
    let (width, height) = if turn.swaps() {
        (rect.height() as f32, rect.width() as f32)
    } else {
        (rect.width() as f32, rect.height() as f32)
    };
    let Some(mut doc) = PdfOpener::new()?.open_memory(path, data) else {
        eprintln!("Can't open image {}.", path);
        return None;
    };
    let (w, h) = doc.dims(0)?;
    let scale = (width / w).min(height / h);
    let (pixmap, _) = doc.pixmap(Location::Exact(0), scale, CURRENT_DEVICE.color_samples())?;
    Some(turned(&pixmap, turn))
}

impl View for ImageViewer {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        _bus: &mut Bus,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        if let Event::Device(DeviceEvent::RotateScreen(n)) = *evt {
            if n != self.rotation {
                if let Some(pixmap) = fit(
                    &self.path,
                    &self.data,
                    self.rect,
                    n,
                    context.display.rotation,
                ) {
                    self.rotation = n;
                    self.pixmap = pixmap;
                    rq.add(RenderData::new(self.id, self.rect, UpdateMode::Full));
                }
            }
            return true;
        }
        if closes(evt) {
            hub.send(Event::Close(ViewId::ImageViewer)).ok();
        }
        matches!(
            evt,
            Event::Gesture(..)
                | Event::Device(DeviceEvent::Finger { .. } | DeviceEvent::Button { .. })
        )
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, _fonts: &mut Fonts) {
        fb.draw_rectangle(&self.rect, WHITE);
        let x0 = self.rect.min.x + (self.rect.width() as i32 - self.pixmap.width as i32) / 2;
        let y0 = self.rect.min.y + (self.rect.height() as i32 - self.pixmap.height as i32) / 2;
        fb.draw_pixmap(&self.pixmap, pt!(x0, y0));
        // Night mode inverts the whole screen; keep the image as it is, like the reader does.
        if fb.inverted() {
            fb.invert_region(&rect![
                x0,
                y0,
                x0 + self.pixmap.width as i32,
                y0 + self.pixmap.height as i32
            ]);
        }
    }

    fn view_id(&self) -> Option<ViewId> {
        Some(ViewId::ImageViewer)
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
    fn closes_at_the_end_of_a_tap_a_swipe_or_a_page_button_press_only() {
        let button = |code, status| {
            Event::Device(DeviceEvent::Button {
                time: 0.0,
                code,
                status,
            })
        };
        assert!(closes(&Event::Gesture(GestureEvent::Tap(pt!(1, 2)))));
        assert!(closes(&Event::Gesture(GestureEvent::Swipe {
            dir: crate::geom::Dir::South,
            start: pt!(0, 0),
            end: pt!(0, 9)
        })));
        assert!(closes(&button(ButtonCode::Forward, ButtonStatus::Released)));
        assert!(!closes(&button(ButtonCode::Forward, ButtonStatus::Pressed)));
        assert!(!closes(&Event::Gesture(GestureEvent::HoldFingerLong(
            pt!(1, 2),
            0
        ))));
    }
}
