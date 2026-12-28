use crate::color::{BLACK, TEXT_NORMAL};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{Fonts, font_from_style, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, Pixmap};
use crate::geom::{Dir, Rectangle};
use crate::unit::scale_by_dpi;
use super::{View, Event, Hub, Bus, Id, ID_FEEDER, RenderQueue, THICKNESS_LARGE};
use super::turn::{Turn, turned};

/// The banner along the bottom of the sleep screen.
pub struct SleepStatus {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    text: String,
    /// From the orientation the sleep screen is looked at to the display's.
    turn: Turn,
}

impl SleepStatus {
    pub fn new(screen: Rectangle, turn: Turn, text: String, fonts: &mut Fonts) -> SleepStatus {
        let x_height = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi).x_heights.0 as i32;
        SleepStatus {
            id: ID_FEEDER.next(),
            rect: banner_rect(screen, turn, 3 * x_height),
            children: Vec::new(),
            text,
            turn,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: String) {
        self.text = text;
    }
}

fn banner_rect(screen: Rectangle, turn: Turn, thickness: i32) -> Rectangle {
    let mut rect = screen;
    match turn.bottom() {
        Dir::North => rect.max.y = screen.min.y + thickness,
        Dir::East => rect.min.x = screen.max.x - thickness,
        Dir::South => rect.min.y = screen.max.y - thickness,
        Dir::West => rect.max.x = screen.min.x + thickness,
    }
    rect
}

impl View for SleepStatus {
    fn handle_event(&mut self, _evt: &Event, _hub: &Hub, _bus: &mut Bus, _rq: &mut RenderQueue, _context: &mut Context) -> bool {
        false
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        let dpi = CURRENT_DEVICE.dpi;
        let (mut width, mut height) = (self.rect.width(), self.rect.height());
        if self.turn.swaps() {
            (width, height) = (height, width);
        }
        // Drawn upright, then turned as a whole: the text can only be drawn upright.
        let mut banner = Pixmap::new(width, height, CURRENT_DEVICE.color_samples());
        let line = scale_by_dpi(THICKNESS_LARGE, dpi) as i32;
        banner.draw_rectangle(&rect![0, 0, width as i32, line], BLACK);

        let font = font_from_style(fonts, &NORMAL_STYLE, dpi);
        let x_height = font.x_heights.0 as i32;
        let max_width = width as i32 - 2 * font.em() as i32;
        let plan = font.plan(&self.text, Some(max_width), None);
        let dx = (width as i32 - plan.width) / 2;
        let dy = (height as i32 - x_height) / 2;
        font.render(&mut banner, TEXT_NORMAL[1], &plan, pt!(dx, height as i32 - dy));

        fb.draw_pixmap(&turned(&banner, self.turn), self.rect.min);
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
    use crate::device::{Device, Orientation};

    #[test]
    fn the_banner_lies_along_the_bottom_of_what_it_is_turned_for() {
        // One black pixel at the bottom of an upright 3×3 image.
        let mark = Pixmap { width: 3, height: 3, samples: 1, data: vec![255, 255, 255, 255, 255, 255, 255, 0, 255] };
        for product in ["monza", "storm", "frost"] {
            let device = Device::new(product, "");
            for from in 0..4 {
                let (w, h) = match device.orientation(from) {
                    Orientation::Portrait => (1264, 1680),
                    Orientation::Landscape => (1680, 1264),
                };
                let screen = rect![0, 0, w, h];
                for to in 0..4 {
                    let turn = Turn::between(&device, to, from);
                    let turned = turned(&mark, turn);
                    let expected = match turned.data.iter().position(|&c| c == 0).unwrap() {
                        7 => rect![0, h - 63, w, h],
                        1 => rect![0, 0, w, 63],
                        5 => rect![w - 63, 0, w, h],
                        3 => rect![0, 0, 63, h],
                        i => panic!("mark at {i}"),
                    };
                    assert_eq!(banner_rect(screen, turn, 63), expected, "{product} {to} on {from}");
                    if to == from {
                        assert_eq!(expected, rect![0, h - 63, w, h]);
                    }
                }
            }
        }
    }
}
