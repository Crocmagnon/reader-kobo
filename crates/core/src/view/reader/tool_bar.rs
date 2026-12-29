use crate::device::CURRENT_DEVICE;
use crate::framebuffer::Framebuffer;
use crate::metadata::ReaderInfo;
use crate::metadata::{DEFAULT_CONTRAST_EXPONENT, DEFAULT_CONTRAST_GRAY};
use crate::view::{View, Event, Hub, Bus, Id, ID_FEEDER, RenderQueue, SliderId, ViewId, THICKNESS_MEDIUM};
use crate::view::filler::Filler;
use crate::view::slider::Slider;
use crate::view::icon::Icon;
use crate::view::labeled_icon::LabeledIcon;
use crate::gesture::GestureEvent;
use crate::input::{DeviceEvent, FingerStatus};
use crate::unit::scale_by_dpi;
use crate::geom::Rectangle;
use crate::font::Fonts;
use crate::color::{SEPARATOR_NORMAL, WHITE};
use crate::context::Context;

#[derive(Debug)]
pub struct ToolBar {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
}

impl ToolBar {
    /// The settings of a document with fixed pages.
    pub fn new(rect: Rectangle, reader_info: Option<&ReaderInfo>) -> ToolBar {
        let id = ID_FEEDER.next();
        let mut children = Vec::new();
        let dpi = CURRENT_DEVICE.dpi;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let side = (rect.height() as i32 + thickness) / 2 - thickness;
        let remaining_width = rect.width() as i32 - 2 * side;
        let slider_width = remaining_width / 2;
        // First row.
        let contrast_icon_rect = rect![rect.min.x, rect.min.y,
                                       rect.min.x + side, rect.min.y + side];
        let contrast_icon = Icon::new("contrast",
                                      contrast_icon_rect,
                                      Event::ToggleNear(ViewId::ContrastExponentMenu, contrast_icon_rect));
        children.push(Box::new(contrast_icon) as Box<dyn View>);

        let contrast_exponent = reader_info.and_then(|r| r.contrast_exponent)
                                           .unwrap_or(DEFAULT_CONTRAST_EXPONENT);
        let slider = Slider::new(rect![rect.min.x + side, rect.min.y,
                                       rect.min.x + side + slider_width, rect.min.y + side],
                                 SliderId::ContrastExponent,
                                 contrast_exponent,
                                 1.0,
                                 5.0,
                                 0.1);
        children.push(Box::new(slider) as Box<dyn View>);

        let gray_icon_rect = rect![rect.min.x + side + slider_width, rect.min.y,
                                   rect.min.x + 2 * side + slider_width, rect.min.y + side];
        let gray_icon = Icon::new("gray",
                                  gray_icon_rect,
                                  Event::ToggleNear(ViewId::ContrastGrayMenu, gray_icon_rect));
        children.push(Box::new(gray_icon) as Box<dyn View>);

        let contrast_gray = reader_info.and_then(|r| r.contrast_gray)
                                       .unwrap_or(DEFAULT_CONTRAST_GRAY);
        let slider = Slider::new(rect![rect.min.x + 2 * side + slider_width, rect.min.y,
                                       rect.max.x - side / 3, rect.min.y + side],
                                 SliderId::ContrastGray,
                                 contrast_gray,
                                 0.0,
                                 255.0,
                                 1.0);
        children.push(Box::new(slider) as Box<dyn View>);

        let filler = Filler::new(rect![rect.max.x - side / 3,
                                       rect.min.y,
                                       rect.max.x,
                                       rect.min.y + side],
                                 WHITE);
        children.push(Box::new(filler) as Box<dyn View>);

        // Separator.
        let separator = Filler::new(rect![rect.min.x, rect.min.y + side,
                                          rect.max.x, rect.max.y - side],
                                    SEPARATOR_NORMAL);
        children.push(Box::new(separator) as Box<dyn View>);

        // Start of second row.
        let crop_icon = Icon::new("crop",
                                  rect![rect.min.x, rect.max.y - side,
                                        rect.min.x + side, rect.max.y],
                                  Event::Show(ViewId::MarginCropper));
        children.push(Box::new(crop_icon) as Box<dyn View>);

        let remaining_width = rect.width() as i32 - 3 * side;
        let margin_label_width = (2 * side).min(remaining_width);
        let big_padding = (remaining_width - margin_label_width) / 2;
        let small_padding = remaining_width - margin_label_width - big_padding;

        let filler = Filler::new(rect![rect.min.x + side,
                                       rect.max.y - side,
                                       rect.min.x + side + small_padding,
                                       rect.max.y],
                                 WHITE);
        children.push(Box::new(filler) as Box<dyn View>);

        let margin_width = reader_info.and_then(|r| r.screen_margin_width)
                                      .unwrap_or(0);
        let margin_icon = LabeledIcon::new("margin",
                                           rect![rect.min.x + side + small_padding,
                                                 rect.max.y - side,
                                                 rect.max.x - 2 * side - big_padding,
                                                 rect.max.y],
                                           Event::Show(ViewId::MarginWidthMenu),
                                           format!("{} mm", margin_width));
        children.push(Box::new(margin_icon) as Box<dyn View>);

        let filler = Filler::new(rect![rect.max.x - 2 * side - big_padding,
                                       rect.max.y - side,
                                       rect.max.x - 2 * side,
                                       rect.max.y],
                                 WHITE);
        children.push(Box::new(filler) as Box<dyn View>);

        children.push(Box::new(Filler::new(rect![rect.max.x - 2 * side, rect.max.y - side, rect.max.x - side, rect.max.y], WHITE)) as Box<dyn View>);
        children.push(Box::new(Icon::new("toc", rect![rect.max.x - side, rect.max.y - side, rect.max.x, rect.max.y], Event::Show(ViewId::TableOfContents))) as Box<dyn View>);

        ToolBar {
            id,
            rect,
            children,
        }
    }

    pub fn update_margin_width(&mut self, margin_width: i32, rq: &mut RenderQueue) {
        if let Some(labeled_icon) = self.children[8].downcast_mut::<LabeledIcon>() {
            labeled_icon.update(&format!("{} mm", margin_width), rq);
        }
    }

    pub fn update_contrast_exponent_slider(&mut self, exponent: f32, rq: &mut RenderQueue) {
        let slider = self.children[1].as_mut().downcast_mut::<Slider>().unwrap();
        slider.update(exponent, rq);
    }

    pub fn update_contrast_gray_slider(&mut self, gray: f32, rq: &mut RenderQueue) {
        let slider = self.children[3].as_mut().downcast_mut::<Slider>().unwrap();
        slider.update(gray, rq);
    }
}

impl View for ToolBar {
    fn handle_event(&mut self, evt: &Event, _hub: &Hub, _bus: &mut Bus, _rq: &mut RenderQueue, _context: &mut Context) -> bool {
        match *evt {
            Event::Gesture(GestureEvent::Tap(center)) |
            Event::Gesture(GestureEvent::HoldFingerShort(center, ..)) if self.rect.includes(center) => true,
            Event::Gesture(GestureEvent::Swipe { start, .. }) if self.rect.includes(start) => true,
            // Not the lifts: a slider dragged from above the bar waits for its own.
            Event::Device(DeviceEvent::Finger { status, position, .. })
                if status != FingerStatus::Up && self.rect.includes(position) => true,
            _ => false,
        }
    }

    fn render(&self, _fb: &mut dyn Framebuffer, _rect: Rectangle, _fonts: &mut Fonts) {
    }

    fn resize(&mut self, rect: Rectangle, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        let dpi = CURRENT_DEVICE.dpi;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let side = (rect.height() as i32 + thickness) / 2 - thickness;

        let mut index = 0;

        let remaining_width = rect.width() as i32 - 2 * side;
        let slider_width = remaining_width / 2;

        // First row.
        let contrast_icon_rect = rect![rect.min.x, rect.min.y,
                                       rect.min.x + side, rect.min.y + side];

        self.children[index].resize(contrast_icon_rect, hub, rq, context);
        index += 1;

        self.children[index].resize(rect![rect.min.x + side, rect.min.y,
                                          rect.min.x + side + slider_width, rect.min.y + side],
                                    hub, rq, context);
        index += 1;

        let gray_icon_rect = rect![rect.min.x + side + slider_width, rect.min.y,
                                   rect.min.x + 2 * side + slider_width, rect.min.y + side];

        self.children[index].resize(gray_icon_rect, hub, rq, context);
        index += 1;

        self.children[index].resize(rect![rect.min.x + 2 * side + slider_width, rect.min.y,
                                          rect.max.x - side / 3, rect.min.y + side],
                                    hub, rq, context);
        index += 1;

        self.children[index].resize(rect![rect.max.x - side / 3,
                                          rect.min.y,
                                          rect.max.x,
                                          rect.min.y + side],
                                    hub, rq, context);
        index += 1;

        // Separator.
        self.children[index].resize(rect![rect.min.x, rect.min.y + side,
                                          rect.max.x, rect.max.y - side],
                                    hub, rq, context);
        index += 1;

        // Start of second row.
        self.children[index].resize(rect![rect.min.x, rect.max.y - side,
                                          rect.min.x + side, rect.max.y],
                                    hub, rq, context);
        index += 1;

        let remaining_width = rect.width() as i32 - 3 * side;
        let margin_label_width = self.children[index+1].rect().width() as i32;
        let big_padding = (remaining_width - margin_label_width) / 2;
        let small_padding = remaining_width - margin_label_width - big_padding;

        self.children[index].resize(rect![rect.min.x + side,
                                          rect.max.y - side,
                                          rect.min.x + side + small_padding,
                                          rect.max.y],
                                    hub, rq, context);

        index += 1;
        self.children[index].resize(rect![rect.min.x + side + small_padding,
                                          rect.max.y - side,
                                          rect.max.x - 2 * side - big_padding,
                                          rect.max.y],
                                    hub, rq, context);
        index += 1;
        self.children[index].resize(rect![rect.max.x - 2 * side - big_padding,
                                          rect.max.y - side,
                                          rect.max.x - 2 * side,
                                          rect.max.y],
                                    hub, rq, context);
        index += 1;

        self.children[index].resize(rect![rect.max.x - 2 * side, rect.max.y - side,
                                          rect.max.x - side, rect.max.y],
                                    hub, rq, context);
        index += 1;

        self.children[index].resize(rect![rect.max.x - side, rect.max.y - side,
                                          rect.max.x, rect.max.y],
                                    hub, rq, context);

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
