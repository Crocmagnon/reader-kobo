use super::icon::ICONS_PIXMAPS;
use super::label::Label;
use super::{
    Align, Bus, Event, Hub, Id, RenderData, RenderQueue, View, ID_FEEDER, THICKNESS_MEDIUM,
};
use crate::color::{TEXT_INVERTED_HARD, TEXT_NORMAL};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::{BorderSpec, Rectangle};
use crate::gesture::GestureEvent;
use crate::input::{DeviceEvent, FingerStatus};
use crate::unit::scale_by_dpi;

pub enum Face {
    Icon(&'static str),
    Text(String),
    /// A label on the left and its value on the right.
    Choice(String, String),
    /// A label and a box, ticked while the screen is inverted.
    Inversion(String),
}

/// A zone that inverts whole when touched, whatever it shows. Without an event it is greyed.
pub struct TouchZone {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    face: Face,
    event: Option<Event>,
    active: bool,
}

impl TouchZone {
    pub fn new(rect: Rectangle, face: Face, event: Option<Event>) -> TouchZone {
        TouchZone {
            id: ID_FEEDER.next(),
            rect,
            children: Vec::new(),
            face,
            event,
            active: false,
        }
    }
}

impl View for TouchZone {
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
                FingerStatus::Down if self.event.is_some() && self.rect.includes(position) => {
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
                if let Some(event) = &self.event {
                    bus.push_back(event.clone());
                }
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
        let foreground = if self.event.is_some() {
            scheme[1]
        } else {
            scheme[2]
        };
        fb.draw_rectangle(&self.rect, scheme[0]);

        match self.face {
            Face::Icon(name) => {
                let pixmap = &ICONS_PIXMAPS[name];
                let dx = (self.rect.width() as i32 - pixmap.width as i32) / 2;
                let dy = (self.rect.height() as i32 - pixmap.height as i32) / 2;
                fb.draw_blended_pixmap(pixmap, self.rect.min + pt!(dx, dy), foreground);
            }
            Face::Text(ref text) => {
                let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
                let plan = font.plan(text, Some(self.rect.width() as i32), None);
                let dx = (self.rect.width() as i32 - plan.width) / 2;
                let y = self.rect.max.y - (self.rect.height() as i32 - font.x_heights.0 as i32) / 2;
                font.render(fb, foreground, &plan, pt!(self.rect.min.x + dx, y));
            }
            Face::Choice(ref label, ref value) => {
                let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
                let padding = font.em() as i32 / 2;
                let y = self.rect.max.y - (self.rect.height() as i32 - font.x_heights.0 as i32) / 2;
                let label = font.plan(label, None, None);
                font.render(fb, foreground, &label, pt!(self.rect.min.x + padding, y));
                let max_width = self.rect.width() as i32 - label.width - 3 * padding;
                let value = font.plan(&format!("{value}  ›"), Some(max_width), None);
                font.render(
                    fb,
                    foreground,
                    &value,
                    pt!(self.rect.max.x - padding - value.width, y),
                );
            }
            Face::Inversion(ref label) => {
                let dpi = CURRENT_DEVICE.dpi;
                let ticked = fb.inverted();
                let font = font_from_style(fonts, &NORMAL_STYLE, dpi);
                let padding = font.em() as i32;
                let height = self.rect.height() as i32;
                let y = self.rect.max.y - (height - font.x_heights.0 as i32) / 2;
                let label = font.plan(label, None, None);
                font.render(fb, foreground, &label, pt!(self.rect.min.x + padding, y));
                let side = 2 * height / 5;
                let corner = pt!(
                    self.rect.max.x - padding - side,
                    self.rect.min.y + (height - side) / 2
                );
                fb.draw_rectangle_outline(
                    &rect![corner, corner + pt!(side, side)],
                    &BorderSpec {
                        thickness: scale_by_dpi(THICKNESS_MEDIUM, dpi) as u16,
                        color: foreground,
                    },
                );
                if ticked {
                    let pixmap = &ICONS_PIXMAPS["check_mark"];
                    let dx = (side - pixmap.width as i32) / 2;
                    let dy = (side - pixmap.height as i32) / 2;
                    fb.draw_blended_pixmap(pixmap, corner + pt!(dx, dy), foreground);
                }
            }
        }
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

/// « label  −  value  + ».
pub struct StepperRow {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
}

impl StepperRow {
    /// `down` and `up` are what the buttons send; `None` greys the button. A tap on the value
    /// sends `edit`.
    pub fn new(
        rect: Rectangle,
        label: String,
        value: String,
        down: Option<Event>,
        up: Option<Event>,
        edit: Event,
    ) -> StepperRow {
        let height = rect.height() as i32;
        let (button, shown) = (6 * height / 5, 8 * height / 5);
        let minus_x = rect.max.x - 2 * button - shown;
        let value_x = minus_x + button;
        let plus_x = value_x + shown;
        let children: Vec<Box<dyn View>> = vec![
            Box::new(Label::new(
                rect![rect.min.x, rect.min.y, minus_x, rect.max.y],
                label,
                Align::Left(height / 5),
            )),
            Box::new(TouchZone::new(
                rect![minus_x, rect.min.y, value_x, rect.max.y],
                Face::Icon("minus"),
                down,
            )),
            Box::new(TouchZone::new(
                rect![value_x, rect.min.y, plus_x, rect.max.y],
                Face::Text(value),
                Some(edit),
            )),
            Box::new(TouchZone::new(
                rect![plus_x, rect.min.y, rect.max.x, rect.max.y],
                Face::Icon("plus"),
                up,
            )),
        ];
        StepperRow {
            id: ID_FEEDER.next(),
            rect,
            children,
        }
    }
}

impl View for StepperRow {
    fn handle_event(
        &mut self,
        _evt: &Event,
        _hub: &Hub,
        _bus: &mut Bus,
        _rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        false
    }

    fn render(&self, _fb: &mut dyn Framebuffer, _rect: Rectangle, _fonts: &mut Fonts) {}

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
    use crate::reader_hub::test_support::TempDir;
    use crate::view::intermission::tests::context;

    /// What a tap at `x` sends out of the row.
    fn tapped(row: &mut StepperRow, x: i32) -> Vec<String> {
        let (hub, _events) = std::sync::mpsc::channel();
        let mut bus = Bus::new();
        let library = TempDir::new("stepper-row");
        let mut context = context(&library);
        let tap = Event::Gesture(GestureEvent::Tap(pt!(x, 50)));
        crate::view::handle_event(
            row,
            &tap,
            &hub,
            &mut bus,
            &mut RenderQueue::new(),
            &mut context,
        );
        bus.iter().map(|event| format!("{event:?}")).collect()
    }

    #[test]
    fn each_button_sends_its_event_and_a_greyed_one_nothing() {
        let rect = rect![0, 0, 1000, 100];
        let mut row = StepperRow::new(
            rect,
            "Taille".to_string(),
            "11".to_string(),
            Some(Event::Back),
            Some(Event::Validate),
            Event::Cancel,
        );
        let (minus, plus) = (rect.max.x - 340, rect.max.x - 60);
        assert_eq!(tapped(&mut row, minus), ["Back"]);
        assert_eq!(tapped(&mut row, plus), ["Validate"]);
        assert_eq!(tapped(&mut row, rect.max.x - 200), ["Cancel"]);

        let mut row = StepperRow::new(
            rect,
            "Taille".to_string(),
            "11".to_string(),
            None,
            None,
            Event::Cancel,
        );
        assert_eq!(tapped(&mut row, minus), Vec::<String>::new());
        assert_eq!(tapped(&mut row, plus), Vec::<String>::new());
    }
}
