use super::layout_setting::Stepper;
use crate::color::{BLACK, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::Fonts;
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::Rectangle;
use crate::gesture::GestureEvent;
use crate::input::DeviceEvent;
use crate::settings::ReaderSettings;
use crate::unit::scale_by_dpi;
use crate::view::filler::Filler;
use crate::view::stepper_row::{Face, StepperRow, TouchZone};
use crate::view::{Bus, Event, Hub, Id, RenderData, RenderQueue, View, ViewId, ID_FEEDER};
use crate::view::{SMALL_BAR_HEIGHT, THICKNESS_MEDIUM};

const ROWS: i32 = 6;

/// The `[reader]` settings, changed over the open book.
pub struct LayoutPanel {
    id: Id,
    rect: Rectangle,
    columns: i32,
    children: Vec<Box<dyn View>>,
}

/// One column in portrait, two in landscape to leave some text in sight.
fn columns(screen: Rectangle) -> i32 {
    if screen.width() > screen.height() {
        2
    } else {
        1
    }
}

fn thickness() -> i32 {
    scale_by_dpi(THICKNESS_MEDIUM, CURRENT_DEVICE.dpi) as i32
}

impl LayoutPanel {
    /// The bottom of `screen`, half of it at most.
    pub fn rect_in(screen: Rectangle) -> Rectangle {
        let rows = ROWS / columns(screen);
        let row = (scale_by_dpi(SMALL_BAR_HEIGHT, CURRENT_DEVICE.dpi) as i32)
            .min((screen.height() as i32 / 2 - thickness()) / rows);
        rect![
            screen.min.x,
            screen.max.y - rows * row - thickness(),
            screen.max.x,
            screen.max.y
        ]
    }

    /// `rect` comes from `rect_in`.
    pub fn new(rect: Rectangle, settings: &ReaderSettings, context: &Context) -> LayoutPanel {
        let columns = columns(Rectangle::from(context.display.dims));
        let mut panel = LayoutPanel {
            id: ID_FEEDER.next(),
            rect,
            columns,
            children: Vec::new(),
        };
        panel.lay_out(settings);
        panel
    }

    pub fn update(&mut self, settings: &ReaderSettings, rq: &mut RenderQueue) {
        self.lay_out(settings);
        rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
    }

    fn lay_out(&mut self, settings: &ReaderSettings) {
        let rect = self.rect;
        let top = rect.min.y + thickness();
        let columns = self.columns;
        let rows = ROWS / columns;
        let height = (rect.max.y - top) / rows;
        let width = rect.width() as i32 / columns;
        let cell = |n: i32| {
            let (column, line) = (n / rows, n % rows);
            let x = rect.min.x + column * width;
            let max_x = if column == columns - 1 {
                rect.max.x
            } else {
                x + width
            };
            rect![x, top + line * height, max_x, top + (line + 1) * height]
        };

        let mut children: Vec<Box<dyn View>> = vec![Box::new(Filler::new(
            rect![rect.min.x, rect.min.y, rect.max.x, top],
            BLACK,
        ))];
        let steppers = [
            Stepper::FontSize,
            Stepper::LineHeight,
            Stepper::MarginWidth,
            Stepper::FontWeight,
        ];
        for (n, stepper) in steppers.into_iter().enumerate() {
            let step = |up| {
                stepper
                    .next(up, settings)
                    .map(|_| Event::StepLayout(stepper, up))
            };
            children.push(Box::new(StepperRow::new(
                cell(n as i32),
                stepper.label().to_string(),
                stepper.text(settings),
                step(false),
                step(true),
                Event::EditLayout(stepper),
            )));
        }
        let choices = [
            (
                "Police",
                settings.font_family.clone(),
                ViewId::FontFamilyMenu,
            ),
            (
                "Alignement",
                settings.text_align.label().to_string(),
                ViewId::TextAlignMenu,
            ),
        ];
        for (n, (label, value, menu)) in choices.into_iter().enumerate() {
            let rect = cell(4 + n as i32);
            // The menu points at the value, not at the blank middle of the row.
            let shown = rect![
                rect.max.x - rect.width() as i32 / 3,
                rect.min.y,
                rect.max.x,
                rect.max.y
            ];
            children.push(Box::new(TouchZone::new(
                rect,
                Face::Choice(label.to_string(), value),
                Some(Event::ToggleNear(menu, shown)),
            )));
        }
        self.children = children;
    }
}

impl View for LayoutPanel {
    fn handle_event(
        &mut self,
        evt: &Event,
        _hub: &Hub,
        bus: &mut Bus,
        _rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        match *evt {
            Event::Gesture(GestureEvent::Tap(center)) if !self.rect.includes(center) => {
                bus.push_back(Event::Close(ViewId::LayoutPanel));
                true
            }
            // The buttons of the e-reader still turn the pages.
            Event::Gesture(
                GestureEvent::HoldButtonShort(..) | GestureEvent::HoldButtonLong(..),
            ) => false,
            Event::Gesture(..) | Event::Device(DeviceEvent::Finger { .. }) => true,
            _ => false,
        }
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, _fonts: &mut Fonts) {
        fb.draw_rectangle(&self.rect, WHITE);
    }

    fn is_background(&self) -> bool {
        true
    }

    fn view_id(&self) -> Option<ViewId> {
        Some(ViewId::LayoutPanel)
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
    fn the_panel_sticks_to_the_bottom_and_takes_half_the_screen_at_most() {
        for screen in [rect![0, 0, 1264, 1680], rect![0, 0, 1680, 1264]] {
            let panel = LayoutPanel::rect_in(screen);
            assert_eq!(
                (panel.min.x, panel.max.x, panel.max.y),
                (0, screen.max.x, screen.max.y)
            );
            assert!(panel.height() <= screen.height() / 2, "{panel}");
            assert!(panel.height() > screen.height() / 8, "{panel}");
        }
    }
}
