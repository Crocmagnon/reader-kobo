use super::button::Button;
use super::label::Label;
use super::{Align, Bus, Event, Hub, Id, RenderQueue, View, ViewId, ID_FEEDER};
use super::{BORDER_RADIUS_MEDIUM, CLOSE_IGNITION_DELAY, THICKNESS_LARGE};
use crate::color::{BLACK, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Fonts, NORMAL_STYLE};
use crate::framebuffer::Framebuffer;
use crate::geom::{BorderSpec, CornerSpec, Rectangle};
use crate::gesture::GestureEvent;
use crate::unit::scale_by_dpi;
use std::thread;

const LABEL_VALIDATE: &str = "OK";
const LABEL_CANCEL: &str = "Annuler";

struct Layout {
    rect: Rectangle,
    lines: Vec<Rectangle>,
    /// From left to right.
    buttons: Vec<Rectangle>,
}

fn layout(
    display: (u32, u32),
    padding: i32,
    button_height: i32,
    text_width: i32,
    button_width: i32,
    lines: usize,
    two_buttons: bool,
) -> Layout {
    let (width, height) = (display.0 as i32, display.1 as i32);
    // A lone line is as high as a button; several are set closer together.
    let line_height = if lines == 1 {
        button_height
    } else {
        3 * button_height / 4
    };

    // Two buttons side by side, with a padding between them.
    let buttons_width = if two_buttons {
        (2 * button_width + 5 * padding).min(width)
    } else {
        0
    };
    let dialog_width = (text_width.max(width / 2) + 3 * padding).max(buttons_width);
    let dialog_height = lines as i32 * line_height + button_height + 3 * padding;

    let dx = (width - dialog_width) / 2;
    let dy = (height - dialog_height) / 2;
    let rect = rect![dx, dy, dx + dialog_width, dy + dialog_height];

    let lines = (0..lines as i32)
        .map(|index| {
            let top = rect.min.y + padding + index * line_height;
            rect![
                rect.min.x + padding,
                top,
                rect.max.x - padding,
                top + line_height
            ]
        })
        .collect();

    let cancel = rect![
        rect.min.x + padding,
        rect.max.y - button_height - padding,
        rect.min.x + button_width + 2 * padding,
        rect.max.y - padding
    ];
    let validate = rect![
        rect.max.x - button_width - 2 * padding,
        rect.max.y - button_height - padding,
        rect.max.x - padding,
        rect.max.y - padding
    ];
    let buttons = two_buttons
        .then_some(cancel)
        .into_iter()
        .chain(Some(validate))
        .collect();

    Layout {
        rect,
        lines,
        buttons,
    }
}

/// The layout of these texts on the current display.
fn measure(
    lines: &[String],
    cancel_label: Option<&str>,
    validate_label: &str,
    context: &mut Context,
) -> Layout {
    let dpi = CURRENT_DEVICE.dpi;
    let (width, _) = context.display.dims;

    let font = font_from_style(&mut context.fonts, &NORMAL_STYLE, dpi);
    let x_height = font.x_heights.0 as i32;
    let padding = font.em() as i32;

    let max_line_width = width as i32 - 3 * padding;
    let max_button_width = width as i32 / 4;

    let text_width = lines
        .iter()
        .map(|line| font.plan(line, Some(max_line_width), None).width)
        .max()
        .unwrap_or(0);
    let button_width = cancel_label
        .into_iter()
        .chain(Some(validate_label))
        .map(|label| font.plan(label, Some(max_button_width), None).width)
        .max()
        .unwrap_or(0)
        + padding;

    layout(
        context.display.dims,
        padding,
        4 * x_height,
        text_width,
        button_width,
        lines.len(),
        cancel_label.is_some(),
    )
}

/// A button's label, and the event the dialog emits when it's tapped.
type Choice = (String, Option<Event>);

pub struct Dialog {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    view_id: ViewId,
    lines: Vec<String>,
    cancel: Option<Choice>,
    validate: Choice,
    will_close: bool,
}

impl Dialog {
    /// A question answered by `event`, or without one, a message to acknowledge.
    pub fn new(
        view_id: ViewId,
        event: Option<Event>,
        text: String,
        context: &mut Context,
    ) -> Dialog {
        let cancel = event.as_ref().map(|_| (LABEL_CANCEL.to_string(), None));
        let validate = (LABEL_VALIDATE.to_string(), event);
        Dialog::build(view_id, vec![text], cancel, validate, context)
    }

    /// `new` with a question on several lines.
    pub fn question(
        view_id: ViewId,
        lines: Vec<String>,
        event: Event,
        context: &mut Context,
    ) -> Dialog {
        let cancel = (LABEL_CANCEL.to_string(), None);
        let validate = (LABEL_VALIDATE.to_string(), Some(event));
        Dialog::build(view_id, lines, Some(cancel), validate, context)
    }

    /// Two answers, each with its event; a tap outside gives neither.
    pub fn choice(
        view_id: ViewId,
        lines: Vec<String>,
        cancel: (String, Event),
        validate: (String, Event),
        context: &mut Context,
    ) -> Dialog {
        Dialog::build(
            view_id,
            lines,
            Some((cancel.0, Some(cancel.1))),
            (validate.0, Some(validate.1)),
            context,
        )
    }

    fn build(
        view_id: ViewId,
        lines: Vec<String>,
        cancel: Option<Choice>,
        validate: Choice,
        context: &mut Context,
    ) -> Dialog {
        let id = ID_FEEDER.next();
        let cancel_label = cancel.as_ref().map(|(label, _)| label.as_str());
        let layout = measure(&lines, cancel_label, &validate.0, context);

        let mut children: Vec<Box<dyn View>> = Vec::new();

        for (line, rect) in lines.iter().zip(layout.lines) {
            children.push(Box::new(Label::new(rect, line.clone(), Align::Center)));
        }

        let buttons = cancel_label
            .map(|label| (Event::Cancel, label))
            .into_iter()
            .chain(Some((Event::Validate, validate.0.as_str())));

        for ((event, label), rect) in buttons.zip(layout.buttons) {
            children.push(Box::new(Button::new(rect, event, label.to_string())));
        }

        Dialog {
            id,
            rect: layout.rect,
            children,
            view_id,
            lines,
            cancel,
            validate,
            will_close: false,
        }
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// From left to right.
    pub fn button_rects(&self) -> Vec<Rectangle> {
        self.children[self.lines.len()..]
            .iter()
            .map(|button| *button.rect())
            .collect()
    }
}

impl View for Dialog {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        bus: &mut Bus,
        _rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        match *evt {
            Event::Validate | Event::Cancel => {
                if self.will_close {
                    return true;
                }
                let hub2 = hub.clone();
                let view_id = self.view_id;
                thread::spawn(move || {
                    thread::sleep(CLOSE_IGNITION_DELAY);
                    hub2.send(Event::Close(view_id)).ok();
                });
                let choice = if let Event::Validate = *evt {
                    Some(&self.validate)
                } else {
                    self.cancel.as_ref()
                };
                if let Some(event) = choice.and_then(|(_, event)| event.as_ref()) {
                    bus.push_back(event.clone());
                }
                self.will_close = true;
                true
            }
            Event::Gesture(GestureEvent::Tap(center)) if !self.rect.includes(center) => {
                hub.send(Event::Close(self.view_id)).ok();
                true
            }
            Event::Gesture(..) => true,
            _ => false,
        }
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, _fonts: &mut Fonts) {
        let dpi = CURRENT_DEVICE.dpi;

        let border_radius = scale_by_dpi(BORDER_RADIUS_MEDIUM, dpi) as i32;
        let border_thickness = scale_by_dpi(THICKNESS_LARGE, dpi) as u16;

        fb.draw_rounded_rectangle_with_border(
            &self.rect,
            &CornerSpec::Uniform(border_radius),
            &BorderSpec {
                thickness: border_thickness,
                color: BLACK,
            },
            &WHITE,
        );
    }

    fn resize(&mut self, _rect: Rectangle, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        let cancel_label = self.cancel.as_ref().map(|(label, _)| label.as_str());
        let layout = measure(&self.lines, cancel_label, &self.validate.0, context);
        let rects = layout.lines.into_iter().chain(layout.buttons);

        for (child, rect) in self.children.iter_mut().zip(rects) {
            child.resize(rect, hub, rq, context);
        }

        self.rect = layout.rect;
    }

    fn is_background(&self) -> bool {
        true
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

    fn view_id(&self) -> Option<ViewId> {
        Some(self.view_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PADDING: i32 = 46;
    const BUTTON_HEIGHT: i32 = 88;

    #[test]
    fn several_lines_and_their_buttons_fit_without_overlapping() {
        for display in [(1264, 1680), (1680, 1264)] {
            // The widest a line can be.
            let text_width = display.0 as i32 - 3 * PADDING;
            let layout = layout(display, PADDING, BUTTON_HEIGHT, text_width, 260, 4, true);
            assert_eq!((layout.lines.len(), layout.buttons.len()), (4, 2));
            let screen = rect![0, 0, display.0 as i32, display.1 as i32];
            assert!(
                screen.contains(&layout.rect),
                "{display:?}: {:?}",
                layout.rect
            );
            let parts: Vec<_> = layout.lines.iter().chain(&layout.buttons).collect();
            for (i, part) in parts.iter().enumerate() {
                assert!(
                    layout.rect.contains(part),
                    "{display:?}: {part:?} out of {:?}",
                    layout.rect
                );
                assert!(
                    part.width() > 0 && part.height() > 0,
                    "{display:?}: {part:?} is empty"
                );
                for other in &parts[i + 1..] {
                    assert!(
                        !part.overlaps(other),
                        "{display:?}: {part:?} overlaps {other:?}"
                    );
                }
            }
            assert!(
                layout.lines.windows(2).all(|w| w[0].max.y <= w[1].min.y),
                "lines out of order"
            );
            assert!(
                layout.buttons[0].max.x < layout.buttons[1].min.x,
                "buttons out of order"
            );
        }
    }

    #[test]
    fn a_one_line_dialog_is_half_the_screen_wide_and_two_buttons_high() {
        let layout = layout((1264, 1680), PADDING, BUTTON_HEIGHT, 300, 200, 1, true);
        // 1264 / 2 + 3 paddings wide, 2 buttons + 3 paddings high, centred.
        assert_eq!(layout.rect, rect![247, 683, 1017, 997]);
        assert_eq!(layout.lines, [rect![293, 729, 971, 817]]);
        assert_eq!(
            layout.buttons,
            [rect![293, 863, 539, 951], rect![725, 863, 971, 951]]
        );
    }

    #[test]
    fn long_button_labels_widen_the_narrowest_dialog() {
        // The widest labels `measure` allows: a quarter of the screen, plus the padding.
        let layout = layout(
            (1264, 1680),
            PADDING,
            BUTTON_HEIGHT,
            300,
            1264 / 4 + PADDING,
            3,
            true,
        );
        let [cancel, validate] = layout.buttons[..] else {
            panic!("{:?}", layout.buttons)
        };
        assert!(
            cancel.max.x < validate.min.x,
            "{cancel:?} overlaps {validate:?}"
        );
        assert!(
            rect![0, 0, 1264, 1680].contains(&layout.rect),
            "{:?}",
            layout.rect
        );
    }

    #[test]
    fn a_single_button_is_on_the_right() {
        let layout = layout((1264, 1680), PADDING, BUTTON_HEIGHT, 300, 200, 1, false);
        assert_eq!(layout.buttons, [rect![725, 863, 971, 951]]);
    }
}
