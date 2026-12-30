use crate::color::{TEXT_INVERTED_HARD, TEXT_NORMAL};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::Rectangle;
use crate::gesture::GestureEvent;
use crate::input::{DeviceEvent, FingerStatus};
use crate::view::icon::ICONS_PIXMAPS;
use crate::view::{Bus, Event, Hub, Id, RenderData, RenderQueue, View, ID_FEEDER};

/// An icon and its value, touched and inverted as one.
#[derive(Debug)]
pub struct LabeledIcon {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    name: &'static str,
    text: String,
    event: Event,
    active: bool,
}

impl LabeledIcon {
    pub fn new(name: &'static str, rect: Rectangle, event: Event, text: String) -> LabeledIcon {
        LabeledIcon {
            id: ID_FEEDER.next(),
            rect,
            children: Vec::new(),
            name,
            text,
            event,
            active: false,
        }
    }

    pub fn update(&mut self, text: &str, rq: &mut RenderQueue) {
        if self.text != text {
            self.text = text.to_string();
            rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
        }
    }
}

impl View for LabeledIcon {
    fn handle_event(
        &mut self,
        evt: &Event,
        _hub: &Hub,
        bus: &mut Bus,
        rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        match *evt {
            Event::Device(DeviceEvent::Finger {
                status, position, ..
            }) => match status {
                FingerStatus::Down if self.rect.includes(position) => {
                    self.active = true;
                    rq.add(RenderData::new(self.id, self.rect, UpdateMode::Fast));
                    true
                }
                FingerStatus::Up if self.active => {
                    self.active = false;
                    rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
                    true
                }
                _ => false,
            },
            Event::Gesture(GestureEvent::Tap(center)) if self.rect.includes(center) => {
                if let Event::Show(view_id) = self.event {
                    bus.push_back(Event::ToggleNear(view_id, self.rect));
                } else {
                    bus.push_back(self.event.clone());
                }
                true
            }
            Event::Gesture(GestureEvent::HoldFingerShort(center, ..))
                if self.rect.includes(center) =>
            {
                true
            }
            _ => false,
        }
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        let scheme = if self.active {
            TEXT_INVERTED_HARD
        } else {
            TEXT_NORMAL
        };
        fb.draw_rectangle(&self.rect, scheme[0]);

        let side = self.rect.height() as i32;
        let pixmap = &ICONS_PIXMAPS[self.name];
        let offset = pt!(
            (side - pixmap.width as i32) / 2,
            (side - pixmap.height as i32) / 2
        );
        fb.draw_blended_pixmap(pixmap, self.rect.min + offset, scheme[1]);

        let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
        let max_width = self.rect.width() as i32 - side - font.em() as i32;
        let plan = font.plan(&self.text, Some(max_width), None);
        let dy = (side - font.x_heights.0 as i32) / 2;
        font.render(
            fb,
            scheme[1],
            &plan,
            pt!(self.rect.min.x + side, self.rect.max.y - dy),
        );
    }

    fn rect(&self) -> &Rectangle {
        &self.rect
    }

    fn rect_mut(&mut self) -> &mut Rectangle {
        &mut self.rect
    }

    fn resize(
        &mut self,
        rect: Rectangle,
        _hub: &Hub,
        _rq: &mut RenderQueue,
        _context: &mut Context,
    ) {
        if let Event::ToggleNear(_, ref mut event_rect) = self.event {
            *event_rect = rect;
        }
        self.rect = rect;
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
    use crate::reader_hub::test_support::TempDir;
    use crate::view::intermission::tests::context;
    use crate::view::ViewId;

    #[test]
    fn a_menu_opens_where_the_icon_was_moved() {
        let (hub, _events) = std::sync::mpsc::channel();
        let (mut bus, mut rq) = (Bus::new(), RenderQueue::new());
        let library = TempDir::new("labeled-icon");
        let mut context = context(&library);
        let (old, new) = (rect![0, 0, 300, 100], rect![500, 700, 800, 800]);
        let mut icon = LabeledIcon::new(
            "margin",
            old,
            Event::ToggleNear(ViewId::MarginWidthMenu, old),
            "8".to_string(),
        );
        icon.resize(new, &hub, &mut rq, &mut context);
        let tap = Event::Gesture(GestureEvent::Tap(pt!(600, 750)));
        crate::view::handle_event(&mut icon, &tap, &hub, &mut bus, &mut rq, &mut context);
        assert!(
            matches!(bus.front(), Some(Event::ToggleNear(_, rect)) if *rect == new),
            "{bus:?}"
        );
    }
}
