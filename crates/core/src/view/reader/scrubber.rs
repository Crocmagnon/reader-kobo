use crate::color::SEPARATOR_NORMAL;
use crate::color::WHITE;
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::BYTES_PER_PAGE;
use crate::font::Fonts;
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::Rectangle;
use crate::gesture::GestureEvent;
use crate::input::DeviceEvent;
use crate::unit::scale_by_dpi;
use crate::view::filler::Filler;
use crate::view::icon::Icon;
use crate::view::slider::Slider;
use crate::view::{
    Bus, Event, Hub, Id, RenderData, RenderQueue, SliderId, View, ViewId, ID_FEEDER,
    THICKNESS_MEDIUM,
};

#[derive(Debug)]
pub struct Scrubber {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    original_loc: usize,
    current_loc: usize,
    synthetic: bool,
    /// A drag has started: the right button leads back to where it did.
    dragged: bool,
    back_enabled: bool,
}

impl Scrubber {
    /// `book`: the slider of a book, whose left button asks for a page number and which leaves
    /// the search to the bottom bar.
    pub fn new(
        rect: Rectangle,
        current_loc: usize,
        pages_count: usize,
        synthetic: bool,
        book: bool,
    ) -> Scrubber {
        let id = ID_FEEDER.next();
        let mut children = Vec::new();
        let dpi = CURRENT_DEVICE.dpi;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let side = rect.height() as i32;
        let y = rect.min.y + thickness;

        let separator = Filler::new(
            rect![pt!(rect.min.x, rect.min.y), pt!(rect.max.x, y)],
            SEPARATOR_NORMAL,
        );
        children.push(Box::new(separator) as Box<dyn View>);

        let label_width = 3 * side / 2;
        let left_rect = rect![rect.min.x, y, rect.min.x + label_width, rect.max.y];
        let (name, event) = if book {
            ("page-number", Event::Toggle(ViewId::GoToPage))
        } else {
            ("toc", Event::Show(ViewId::TableOfContents))
        };
        children.push(Box::new(Icon::new(name, left_rect, event)) as Box<dyn View>);

        let (current_page, pcount, min) = if synthetic {
            (
                current_loc as f32 / BYTES_PER_PAGE as f32,
                pages_count as f32 / BYTES_PER_PAGE as f32,
                0.0,
            )
        } else {
            (current_loc as f32 + 1.0, pages_count as f32, 1.0)
        };
        let precision = if synthetic {
            if pcount > 10.0 {
                0
            } else if pcount > 5.0 {
                1
            } else {
                2
            }
        } else {
            0
        };
        let slider = Slider::new(
            rect![rect.min.x + label_width, y, rect.max.x - side, rect.max.y],
            SliderId::Scrubber,
            current_page,
            min,
            pcount,
            10f32.powi(-(precision as i32)),
        );
        children.push(Box::new(slider) as Box<dyn View>);

        let back_rect = rect![pt!(rect.max.x - side, y), pt!(rect.max.x, rect.max.y)];
        children.push(if book {
            Box::new(Filler::new(back_rect, WHITE)) as Box<dyn View>
        } else {
            Box::new(Icon::new(
                "search",
                back_rect,
                Event::Show(ViewId::SearchBar),
            )) as Box<dyn View>
        });

        Scrubber {
            id,
            rect,
            children,
            original_loc: current_loc,
            current_loc,
            synthetic,
            dragged: false,
            back_enabled: false,
        }
    }

    pub fn activate(&mut self, rq: &mut RenderQueue) {
        if !self.dragged {
            self.dragged = true;
            let rect = *self.child(3).rect();
            self.children[3] = Box::new(Filler::new(rect, WHITE));
            rq.add(RenderData::new(self.id, rect, UpdateMode::Gui));
        }
    }

    pub fn set_value(&mut self, loc: usize, rq: &mut RenderQueue) {
        if self.current_loc == loc {
            return;
        }
        self.current_loc = loc;
        let page = if self.synthetic {
            loc as f32 / BYTES_PER_PAGE as f32
        } else {
            loc as f32 + 1.0
        };
        self.set_target(page, rq);
        if self.dragged {
            self.update_back_icon(self.original_loc != loc, rq);
        }
    }

    pub fn set_target(&mut self, page: f32, rq: &mut RenderQueue) {
        self.child_mut(2)
            .downcast_mut::<Slider>()
            .unwrap()
            .update(page, rq);
    }

    pub fn update_back_icon(&mut self, enable: bool, rq: &mut RenderQueue) {
        if self.back_enabled != enable {
            let index = 3;
            let back_rect = *self.child(index).rect();
            if enable {
                let back_icon = Icon::new("back", back_rect, Event::GoTo(self.original_loc));
                self.children[index] = Box::new(back_icon) as Box<dyn View>;
            } else {
                let filler = Filler::new(back_rect, WHITE);
                self.children[index] = Box::new(filler) as Box<dyn View>;
            }
            self.back_enabled = enable;
            rq.add(RenderData::new(self.id, back_rect, UpdateMode::Gui));
        }
    }
}

impl View for Scrubber {
    fn handle_event(
        &mut self,
        evt: &Event,
        _hub: &Hub,
        _bus: &mut Bus,
        _rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        match *evt {
            Event::Gesture(GestureEvent::Tap(center))
            | Event::Gesture(GestureEvent::HoldFingerShort(center, ..))
                if self.rect.includes(center) =>
            {
                true
            }
            Event::Gesture(GestureEvent::Swipe { start, .. }) if self.rect.includes(start) => true,
            Event::Device(DeviceEvent::Finger { position, .. }) if self.rect.includes(position) => {
                true
            }
            _ => false,
        }
    }

    fn render(&self, _fb: &mut dyn Framebuffer, _rect: Rectangle, _fonts: &mut Fonts) {}

    fn resize(&mut self, rect: Rectangle, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        let dpi = CURRENT_DEVICE.dpi;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let side = rect.height() as i32;
        let x_scrubber = rect.min.x + 3 * side / 2;
        let y_start = rect.min.y + thickness;
        self.children[0].resize(
            rect![pt!(rect.min.x, rect.min.y), pt!(rect.max.x, y_start)],
            hub,
            rq,
            context,
        );
        self.children[1].resize(
            rect![pt!(rect.min.x, y_start), pt!(x_scrubber, rect.max.y)],
            hub,
            rq,
            context,
        );
        self.children[2].resize(
            rect![pt!(x_scrubber, y_start), pt!(rect.max.x - side, rect.max.y)],
            hub,
            rq,
            context,
        );
        self.children[3].resize(
            rect![pt!(rect.max.x - side, y_start), pt!(rect.max.x, rect.max.y)],
            hub,
            rq,
            context,
        );
        self.rect = rect;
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
    use crate::document::Neighbors;
    use crate::input::FingerStatus;
    use crate::reader_hub::test_support::TempDir;
    use crate::view::intermission::tests::context;
    use crate::view::reader::bottom_bar::BottomBar;
    use crate::view::reader::tool_bar::ToolBar;

    #[test]
    fn the_back_button_leads_to_the_page_the_drag_left() {
        let rect = rect![0, 0, 1000, 100];
        let library = TempDir::new("scrubber");
        let mut context = context(&library);
        let (hub, _events) = std::sync::mpsc::channel();
        for synthetic in [false, true] {
            let mut scrubber = Scrubber::new(rect, 4, 100_000, synthetic, true);
            let mut rq = RenderQueue::new();
            scrubber.activate(&mut rq);
            scrubber.set_value(9000, &mut rq);
            let mut bus = Bus::new();
            let tap = Event::Gesture(GestureEvent::Tap(pt!(rect.max.x - 50, 60)));
            crate::view::handle_event(&mut scrubber, &tap, &hub, &mut bus, &mut rq, &mut context);
            assert!(
                matches!(bus.front(), Some(Event::GoTo(4))),
                "{synthetic}: {bus:?}"
            );
        }
    }

    #[test]
    fn a_drag_lifted_over_another_bar_ends_on_the_slider() {
        let library = TempDir::new("scrubber-lift");
        let mut context = context(&library);
        let (hub, _events) = std::sync::mpsc::channel();
        let neighbors = Neighbors {
            has_previous_page: true,
            has_next_page: true,
        };
        let below = rect![0, 100, 1000, 300];
        let bars: [Box<dyn View>; 2] = [
            Box::new(BottomBar::new(
                below,
                4,
                100,
                String::new(),
                None,
                &neighbors,
                false,
            )),
            Box::new(ToolBar::new(below, None)),
        ];
        for mut bar in bars {
            let mut scrubber = Scrubber::new(rect![0, 0, 1000, 100], 4, 100, false, true);
            let mut bus = Bus::new();
            for (status, y) in [(FingerStatus::Down, 50), (FingerStatus::Up, 150)] {
                let event = Event::Device(DeviceEvent::Finger {
                    id: 0,
                    status,
                    position: pt!(400, y),
                    time: 0.0,
                });
                // As the reader does: the bar, added after the slider, is asked first.
                let mut rq = RenderQueue::new();
                if !crate::view::handle_event(
                    bar.as_mut(),
                    &event,
                    &hub,
                    &mut bus,
                    &mut rq,
                    &mut context,
                ) {
                    crate::view::handle_event(
                        &mut scrubber,
                        &event,
                        &hub,
                        &mut bus,
                        &mut rq,
                        &mut context,
                    );
                }
            }
            assert!(
                matches!(bus.back(), Some(Event::Slider(_, _, FingerStatus::Up))),
                "{bus:?}"
            );
        }
    }
}
