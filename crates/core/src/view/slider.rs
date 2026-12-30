use super::{
    Bus, Event, Hub, Id, RenderData, RenderQueue, SliderId, View, ID_FEEDER, THICKNESS_SMALL,
};
use crate::color::{BLACK, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Fonts, SLIDER_VALUE};
use crate::framebuffer::{Framebuffer, Pixmap, UpdateMode};
use crate::geom::{halves, BorderSpec, CornerSpec, Rectangle};
use crate::input::{DeviceEvent, FingerStatus};
use crate::unit::scale_by_dpi;
use std::thread;
use std::time::{Duration, Instant};

const PROGRESS_HEIGHT: f32 = 7.0;
const BUTTON_DIAMETER: f32 = 46.0;
/// The place of the value, right of the track: four digits.
const VALUE_WIDTH: f32 = 130.0;
/// A drag draws the slider at most this often: a fast monochrome refresh of an e-ink screen
/// takes about 120 ms, and as long again is left to read the value.
const REDRAW_INTERVAL: Duration = Duration::from_millis(250);

/// The multiple of `step` nearest to `value`, or the end it reaches.
fn snap(value: f32, step: f32, min: f32, max: f32) -> f32 {
    if value >= max {
        max
    } else {
        ((value / step).round() * step).clamp(min, max)
    }
}

fn label(value: f32, step: f32) -> String {
    let decimals = if step >= 1.0 {
        0
    } else if step >= 0.1 {
        1
    } else {
        2
    };
    format!("{value:.decimals$}")
}

pub struct Slider {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    slider_id: SliderId,
    value: f32,
    min_value: f32,
    max_value: f32,
    step: f32,
    active: bool,
    last_x: i32,
    /// The value of the last drawing asked for, and when.
    drawn: f32,
    drawn_at: Instant,
    /// The drawing after which a later one was asked for. Not a flag to clear on receipt: going
    /// to sleep, the sleep screen takes the event.
    redraw_after: Option<Instant>,
}

impl Slider {
    pub fn new(
        rect: Rectangle,
        slider_id: SliderId,
        value: f32,
        min_value: f32,
        max_value: f32,
        step: f32,
    ) -> Slider {
        Slider {
            id: ID_FEEDER.next(),
            rect,
            children: Vec::new(),
            slider_id,
            value,
            min_value: min_value.min(value),
            max_value: max_value.max(value),
            step,
            active: false,
            last_x: -1,
            drawn: value,
            drawn_at: Instant::now(),
            redraw_after: None,
        }
    }

    fn track(area: &Rectangle) -> Rectangle {
        let value_width = scale_by_dpi(VALUE_WIDTH, CURRENT_DEVICE.dpi) as i32;
        rect![area.min.x, area.min.y, area.max.x - value_width, area.max.y]
    }

    fn value_at(&self, x_hit: i32) -> f32 {
        let button_diameter = scale_by_dpi(BUTTON_DIAMETER, CURRENT_DEVICE.dpi) as i32;
        let track = Self::track(&self.rect);
        let progress = ((x_hit - track.min.x - button_diameter / 2) as f32
            / (track.width() as i32 - button_diameter) as f32)
            .clamp(0.0, 1.0);
        snap(
            self.min_value + progress * (self.max_value - self.min_value),
            self.step,
            self.min_value,
            self.max_value,
        )
    }

    /// Takes the value under a finger that moved to `x`, unless it only trembled. The ends are
    /// always reached.
    fn follow(&mut self, x: i32) -> bool {
        let value = self.value_at(x);
        let jitter = scale_by_dpi(10.0, CURRENT_DEVICE.dpi) as i32;
        let at_end = value <= self.min_value || value >= self.max_value;
        if value == self.value || ((x - self.last_x).abs() <= jitter && !at_end) {
            return false;
        }
        self.value = value;
        self.last_x = x;
        true
    }

    fn draw(&mut self, data: RenderData, rq: &mut RenderQueue) {
        self.drawn = self.value;
        self.drawn_at = Instant::now();
        rq.add(data);
    }

    /// Draws the dragged value now if the interval allows, else asks to be called back.
    fn draw_dragged(&mut self, hub: &Hub, rq: &mut RenderQueue) {
        if self.value == self.drawn {
            return;
        }
        let wait = REDRAW_INTERVAL.saturating_sub(self.drawn_at.elapsed());
        if wait.is_zero() {
            self.draw(
                RenderData::no_wait(self.id, self.rect, UpdateMode::FastMono),
                rq,
            );
        } else if self.redraw_after != Some(self.drawn_at) {
            self.redraw_after = Some(self.drawn_at);
            let (hub, id) = (hub.clone(), self.id);
            thread::spawn(move || {
                thread::sleep(wait);
                hub.send(Event::RedrawSlider(id)).ok();
            });
        }
    }

    fn draw_at(&self, fb: &mut dyn Framebuffer, area: Rectangle, fonts: &mut Fonts) {
        let dpi = CURRENT_DEVICE.dpi;
        let progress_height = scale_by_dpi(PROGRESS_HEIGHT, dpi) as i32;
        let button_diameter = scale_by_dpi(BUTTON_DIAMETER, dpi) as i32;
        let border_thickness = scale_by_dpi(THICKNESS_SMALL, dpi) as u16;

        let progress = (self.value - self.min_value) / (self.max_value - self.min_value);
        let (small_radius, big_radius) = halves(button_diameter);
        let track = Self::track(&area);
        let x_offset = track.min.x
            + small_radius
            + ((track.width() as f32 - button_diameter as f32) * progress) as i32;

        fb.draw_rectangle(&area, WHITE);

        let (small_mini_radius, big_mini_radius) = halves(progress_height);
        let (small_padding, big_padding) = halves(area.height() as i32 - progress_height);
        let rect = rect![
            track.min.x + small_radius - big_mini_radius,
            track.min.y + small_padding,
            track.max.x - big_radius + small_mini_radius,
            track.max.y - big_padding
        ];

        fb.draw_rounded_rectangle_with_border(
            &rect,
            &CornerSpec::Uniform(small_mini_radius),
            &BorderSpec {
                thickness: border_thickness,
                color: BLACK,
            },
            &|x, _| if x < x_offset { BLACK } else { WHITE },
        );

        let (small_padding, big_padding) = halves(area.height() as i32 - button_diameter);
        let rect = rect![
            x_offset - small_radius,
            area.min.y + small_padding,
            x_offset + big_radius,
            area.max.y - big_padding
        ];
        let fill_color = if self.active { BLACK } else { WHITE };

        fb.draw_rounded_rectangle_with_border(
            &rect,
            &CornerSpec::Uniform(small_radius),
            &BorderSpec {
                thickness: 2 * border_thickness,
                color: BLACK,
            },
            &fill_color,
        );

        let font = font_from_style(fonts, &SLIDER_VALUE, dpi);
        let plan = font.plan(&label(self.value, self.step), None, None);
        let x = track.max.x + (area.max.x - track.max.x - plan.width) / 2;
        let y = area.max.y - (area.height() as i32 - font.x_heights.0 as i32) / 2;
        font.render(fb, BLACK, &plan, pt!(x, y));
    }

    pub fn update(&mut self, value: f32, rq: &mut RenderQueue) {
        if (self.value - value).abs() >= f32::EPSILON {
            if value < self.min_value {
                self.min_value = value;
            }
            if value > self.max_value {
                self.max_value = value;
            }
            self.value = value;
            self.draw(RenderData::new(self.id, self.rect, UpdateMode::Gui), rq);
        }
    }
}

impl View for Slider {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        bus: &mut Bus,
        rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        match *evt {
            Event::Device(DeviceEvent::Finger {
                status, position, ..
            }) => {
                match status {
                    FingerStatus::Down
                        if !self.active && Self::track(&self.rect).includes(position) =>
                    {
                        self.active = true;
                        self.value = self.value_at(position.x);
                        self.last_x = position.x;
                        self.draw(RenderData::new(self.id, self.rect, UpdateMode::Gui), rq);
                        bus.push_back(Event::Slider(self.slider_id, self.value, status));
                        true
                    }
                    FingerStatus::Motion if self.active => {
                        if self.follow(position.x) {
                            bus.push_back(Event::Slider(self.slider_id, self.value, status));
                            self.draw_dragged(hub, rq);
                        }
                        true
                    }
                    FingerStatus::Up if self.active => {
                        self.active = false;
                        // The value stays: motions brought it to the finger, which only trembles
                        // as it lifts.
                        self.draw(RenderData::new(self.id, self.rect, UpdateMode::Gui), rq);
                        bus.push_back(Event::Slider(self.slider_id, self.value, status));
                        true
                    }
                    _ => self.active,
                }
            }
            Event::RedrawSlider(id) if id == self.id => {
                if self.active {
                    self.draw_dragged(hub, rq);
                }
                true
            }
            _ => false,
        }
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        if !self.active {
            self.draw_at(fb, self.rect, fonts);
            return;
        }
        // The fast refresh of a drag shows only black and white. A grey pixel would then differ
        // from what the screen shows, and stay so: a refresh skips the pixels whose value did
        // not change.
        let mut image = Pixmap::new(self.rect.width(), self.rect.height(), 1);
        let rect = image.rect();
        self.draw_at(&mut image, rect, fonts);
        for gray in image.data_mut() {
            *gray = if *gray < 128 {
                BLACK.gray()
            } else {
                WHITE.gray()
            };
        }
        fb.draw_pixmap(&image, self.rect.min);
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
    use crate::reader_hub::test_support::TempDir;
    use crate::view::intermission::tests::context;
    use std::sync::mpsc::{self, Receiver, Sender};

    #[test]
    fn values_go_by_their_step_and_the_ends_stay_reachable() {
        assert_eq!(snap(127.4, 1.0, 0.0, 300.6), 127.0);
        assert_eq!(snap(127.6, 1.0, 0.0, 300.6), 128.0);
        assert_eq!(snap(300.6, 1.0, 0.0, 300.6), 300.6);
        assert_eq!(snap(0.2, 1.0, 0.0, 300.6), 0.0);
        assert_eq!(snap(2.04, 0.1, 1.0, 5.0), 2.0);
        assert_eq!(snap(3.456, 0.01, 0.0, 4.0), 3.46);
        assert_eq!(label(128.0, 1.0), "128");
        assert_eq!(label(2.0, 0.1), "2.0");
        assert_eq!(label(3.456, 0.01), "3.46");
    }

    struct Drag {
        slider: Slider,
        hub: Sender<Event>,
        events: Receiver<Event>,
        context: Context,
        _library: TempDir,
    }

    impl Drag {
        /// 0 to 100 over a track 1000 px wide.
        fn new() -> Drag {
            // Unique: tests of one process run side by side.
            let library = TempDir::new(&format!("slider-{}", ID_FEEDER.next()));
            let context = context(&library);
            let width = 1000 + scale_by_dpi(VALUE_WIDTH, CURRENT_DEVICE.dpi) as i32;
            let slider = Slider::new(
                rect![0, 0, width, 100],
                SliderId::LightIntensity,
                0.0,
                0.0,
                100.0,
                1.0,
            );
            let (hub, events) = mpsc::channel();
            Drag {
                slider,
                hub,
                events,
                context,
                _library: library,
            }
        }

        /// The values sent, and whether the slider asked to be drawn.
        fn send(&mut self, event: Event) -> (Vec<f32>, bool) {
            let (mut bus, mut rq) = (Bus::new(), RenderQueue::new());
            self.slider
                .handle_event(&event, &self.hub, &mut bus, &mut rq, &mut self.context);
            let values = bus
                .iter()
                .filter_map(|e| match e {
                    Event::Slider(_, v, _) => Some(*v),
                    _ => None,
                })
                .collect();
            (values, !rq.is_empty())
        }

        fn finger(&mut self, status: FingerStatus, x: i32) -> (Vec<f32>, bool) {
            self.send(Event::Device(DeviceEvent::Finger {
                id: 0,
                status,
                position: pt!(x, 50),
                time: 0.0,
            }))
        }
    }

    #[test]
    fn a_drag_is_drawn_at_most_once_per_interval() {
        let mut drag = Drag::new();
        assert!(drag.finger(FingerStatus::Down, 500).1);
        // The value follows the finger, the screen waits.
        let (values, drawn) = drag.finger(FingerStatus::Motion, 600);
        assert_eq!((values.len(), drawn), (1, false));
        assert_eq!(values[0].fract(), 0.0);
        let (values, drawn) = drag.finger(FingerStatus::Motion, 700);
        assert_eq!((values.len(), drawn), (1, false));
        // A finger that stops still gets its value drawn.
        let due = drag
            .events
            .recv_timeout(Duration::from_secs(5))
            .expect("a redraw to be asked for");
        assert!(drag.send(due).1);
        assert!(
            drag.events.recv_timeout(REDRAW_INTERVAL * 2).is_err(),
            "asked for once"
        );
    }

    #[test]
    fn lifting_draws_the_value_and_a_jitter_does_not_change_it() {
        let mut drag = Drag::new();
        drag.finger(FingerStatus::Down, 500);
        let shown = drag.finger(FingerStatus::Motion, 700).0[0];
        let (values, drawn) = drag.finger(FingerStatus::Up, 704);
        assert_eq!((values, drawn), (vec![shown], true));
    }

    #[test]
    fn lifting_close_to_where_the_finger_stopped_keeps_the_value_shown() {
        let mut drag = Drag::new();
        drag.slider.max_value = 1000.0; // a value per pixel
        drag.finger(FingerStatus::Down, 500);
        let shown = drag.finger(FingerStatus::Motion, 700).0[0];
        // The finger stops just inside the tolerance, then trembles past it while lifting.
        let jitter = scale_by_dpi(10.0, CURRENT_DEVICE.dpi) as i32;
        assert_eq!(
            drag.finger(FingerStatus::Motion, 700 + jitter - 1).0,
            Vec::<f32>::new()
        );
        assert_eq!(
            drag.finger(FingerStatus::Up, 700 + jitter + 1).0,
            vec![shown]
        );
    }

    #[test]
    fn a_redraw_taken_by_the_sleep_screen_does_not_silence_the_next_ones() {
        let mut drag = Drag::new();
        drag.finger(FingerStatus::Down, 500);
        drag.finger(FingerStatus::Motion, 600);
        drag.events
            .recv_timeout(Duration::from_secs(5))
            .expect("a redraw, never delivered");
        drag.finger(FingerStatus::Up, 600);
        drag.finger(FingerStatus::Down, 700);
        drag.finger(FingerStatus::Motion, 800);
        drag.events
            .recv_timeout(Duration::from_secs(5))
            .expect("a redraw to be asked for");
    }

    #[test]
    fn a_dragged_slider_is_drawn_without_grey() {
        let mut drag = Drag::new();
        drag.finger(FingerStatus::Down, 500);
        let rect = *drag.slider.rect();
        let mut screen = Pixmap::new(rect.width(), rect.height(), 1);
        drag.slider
            .render(&mut screen, rect, &mut drag.context.fonts);
        let greys = screen
            .data()
            .iter()
            .filter(|&&g| g != BLACK.gray() && g != WHITE.gray())
            .count();
        assert_eq!(greys, 0);
        assert!(screen.data().contains(&BLACK.gray()));
    }

    #[test]
    fn a_tap_on_the_value_changes_nothing() {
        let mut drag = Drag::new();
        assert_eq!(drag.finger(FingerStatus::Down, 1040), (Vec::new(), false));
    }
}
