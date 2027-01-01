//! What stands for the definitions while a search takes long: a clock that turns, to show that
//! the e-reader is not stuck, and a button to give up.

use crate::color::{BLACK, TEXT_NORMAL, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::{BorderSpec, CornerSpec, Rectangle};
use crate::gesture::GestureEvent;
use crate::unit::scale_by_dpi;
use crate::view::{Align, Bus, Event, Hub, Id, RenderData, RenderQueue, View, ID_FEEDER};
use crate::view::{SMALL_BAR_HEIGHT, THICKNESS_MEDIUM};
use std::f32::consts::TAU;

const POSITIONS: u8 = 8;

pub struct Waiting {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    position: u8,
}

impl Waiting {
    pub fn new(rect: Rectangle) -> Waiting {
        Waiting {
            id: ID_FEEDER.next(),
            rect,
            children: Vec::new(),
            position: 0,
        }
    }

    pub fn turn(&mut self, rq: &mut RenderQueue) {
        self.position = (self.position + 1) % POSITIONS;
        rq.add(RenderData::new(self.id, self.clock(), UpdateMode::Fast));
    }

    fn unit(&self) -> i32 {
        scale_by_dpi(SMALL_BAR_HEIGHT, CURRENT_DEVICE.dpi) as i32
    }

    fn clock(&self) -> Rectangle {
        let unit = self.unit();
        let center = self.rect.center() - pt!(0, unit);
        rect![center - pt!(unit / 2), center + pt!(unit / 2)]
    }

    fn draw_clock(&self, fb: &mut dyn Framebuffer) {
        let clock = self.clock();
        fb.draw_rectangle(&clock, WHITE);
        let center = clock.center();
        let radius = clock.width() as i32 / 2;
        let stroke = (radius / 6).max(1);
        fb.draw_disk(center, radius, BLACK);
        fb.draw_disk(center, radius - stroke, WHITE);
        let angle = TAU * f32::from(self.position) / f32::from(POSITIONS);
        let length = (radius - 2 * stroke) as f32;
        let tip = center
            + pt!(
                (length * angle.sin()) as i32,
                (-length * angle.cos()) as i32
            );
        let width = (stroke as f32 / 2.0).max(1.0);
        fb.draw_segment(center, tip, width, width, BLACK);
    }

    pub fn cancel_button(&self) -> Rectangle {
        let unit = self.unit();
        let center = self.rect.center() + pt!(0, 3 * unit / 2);
        rect![
            center - pt!(3 * unit / 2, unit / 2),
            center + pt!(3 * unit / 2, unit / 2)
        ]
    }

    fn write(&self, fb: &mut dyn Framebuffer, fonts: &mut Fonts, text: &str, center_y: i32) {
        let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
        let plan = font.plan(text, Some(self.rect.width() as i32), None);
        let dx = Align::Center.offset(plan.width, self.rect.width() as i32);
        let pt = pt!(self.rect.min.x + dx, center_y + font.x_heights.0 as i32 / 2);
        font.render(fb, TEXT_NORMAL[1], &plan, pt);
    }
}

impl View for Waiting {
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
                if self.cancel_button().includes(center) {
                    bus.push_back(Event::Cancel);
                }
                true
            }
            Event::Gesture(GestureEvent::HoldFingerShort(center, _))
            | Event::Gesture(GestureEvent::HoldFingerLong(center, _)) => self.rect.includes(center),
            _ => false,
        }
    }

    fn render(&self, fb: &mut dyn Framebuffer, rect: Rectangle, fonts: &mut Fonts) {
        if rect == self.clock() {
            self.draw_clock(fb);
            return;
        }

        fb.draw_rectangle(&self.rect, WHITE);
        self.draw_clock(fb);

        let button = self.cancel_button();
        fb.draw_rounded_rectangle_with_border(
            &button,
            &CornerSpec::Uniform(button.height() as i32 / 2),
            &BorderSpec {
                thickness: scale_by_dpi(THICKNESS_MEDIUM, CURRENT_DEVICE.dpi) as u16,
                color: TEXT_NORMAL[1],
            },
            &TEXT_NORMAL[0],
        );
        self.write(
            fb,
            fonts,
            "Recherche…",
            self.rect.center().y + self.unit() / 4,
        );
        self.write(fb, fonts, "Annuler", button.center().y);
    }

    fn render_rect(&self, rect: &Rectangle) -> Rectangle {
        // All that `render` paints: the views above are painted again there.
        if *rect == self.clock() {
            *rect
        } else {
            self.rect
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framebuffer::Pixmap;
    use crate::reader_hub::test_support::TempDir;
    use crate::view::intermission::tests::context;

    #[test]
    fn a_turn_of_the_clock_leaves_the_views_above_alone() {
        let dir = TempDir::new("waiting-turn");
        let mut context = context(&dir);
        let mut view = Waiting::new(rect![0, 0, 600, 800]);
        let mut fb = Pixmap::new(600, 800, 1);
        fb.draw_rectangle(view.rect(), BLACK);
        let mut rq = RenderQueue::new();
        view.turn(&mut rq);
        let clock = view.clock();

        view.render(&mut fb, clock, &mut context.fonts);
        assert_eq!(view.render_rect(&clock), clock);
        assert_eq!(fb.get_pixel(clock.min.x as u32, clock.min.y as u32), WHITE);
        assert_eq!(
            fb.get_pixel(clock.min.x as u32 - 1, clock.min.y as u32),
            BLACK
        );
        assert_eq!(fb.get_pixel(5, 5), BLACK);

        // Uncovered in part, it is painted whole, and says so.
        assert_eq!(view.render_rect(&rect![0, 0, 10, 10]), *view.rect());
    }
}
