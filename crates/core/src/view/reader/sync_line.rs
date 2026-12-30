use crate::color::{BLACK, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::Rectangle;
use crate::gesture::GestureEvent;
use crate::input::{DeviceEvent, FingerStatus};
use crate::reader_hub::ui as reader_hub;
use crate::view::{Bus, EntryId, Event, Hub, Id, RenderData, RenderQueue, View, ID_FEEDER};

/// How the sync goes, above the bottom bar of a reader-hub book; a tap asks for one.
pub struct SyncLine {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    text: String,
}

/// What the line reads: the home's status line, once there is one.
pub fn text(context: &Context) -> String {
    reader_hub::status_text(context).unwrap_or_else(|| "Synchroniser".to_string())
}

impl SyncLine {
    pub fn new(rect: Rectangle, text: String) -> SyncLine {
        SyncLine {
            id: ID_FEEDER.next(),
            rect,
            children: Vec::new(),
            text,
        }
    }

    pub fn update(&mut self, text: String, rq: &mut RenderQueue) {
        if self.text != text {
            self.text = text;
            rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

impl View for SyncLine {
    fn handle_event(
        &mut self,
        evt: &Event,
        _hub: &Hub,
        bus: &mut Bus,
        _rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        match *evt {
            Event::Gesture(GestureEvent::Tap(center)) if self.rect.includes(center) => {
                bus.push_back(Event::Select(EntryId::ReaderHubSync));
                true
            }
            Event::Gesture(GestureEvent::HoldFingerShort(center, ..))
                if self.rect.includes(center) =>
            {
                true
            }
            Event::Gesture(GestureEvent::Swipe { start, end, .. })
                if self.rect.includes(start) && self.rect.includes(end) =>
            {
                true
            }
            // Not the lifts: a slider dragged from above the line waits for its own.
            Event::Device(DeviceEvent::Finger {
                status, position, ..
            }) if status != FingerStatus::Up && self.rect.includes(position) => true,
            _ => false,
        }
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
        let max_width = self.rect.width() as i32 - 2 * font.em() as i32;
        let plan = font.plan(&self.text, Some(max_width), None);
        let dx = (self.rect.width() as i32 - plan.width) / 2;
        let dy = (self.rect.height() as i32 - font.x_heights.0 as i32) / 2;
        fb.draw_rectangle(&self.rect, WHITE);
        font.render(
            fb,
            BLACK,
            &plan,
            pt!(self.rect.min.x + dx, self.rect.max.y - dy),
        );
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
