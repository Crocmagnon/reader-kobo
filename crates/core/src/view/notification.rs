use super::common::locate;
use super::intermission::Intermission;
use super::{
    Bus, Event, Hub, Id, RenderData, RenderQueue, View, ID_FEEDER, SMALL_BAR_HEIGHT,
    THICKNESS_LARGE,
};
use crate::color::{BLACK, TEXT_NORMAL, WHITE};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::font::{font_from_style, Font, Fonts, RenderPlan, NORMAL_STYLE};
use crate::framebuffer::{Framebuffer, UpdateMode};
use crate::geom::Rectangle;
use crate::library::take_list_set_aside;
use crate::notices::{DURATION, SHORT_DURATION};
use crate::unit::scale_by_dpi;
use std::thread;
use std::time::Instant;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Band {
    Top,
    Bottom,
}

/// A thin banner across the screen, or over the whole bar along that edge if there is one. It
/// never captures a touch or a gesture.
pub struct Notification {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    text: String,
    edge: Band,
    has_line: bool,
}

/// Three x-heights, black line included.
pub(super) fn banner_height(fonts: &mut Fonts) -> i32 {
    3 * font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi)
        .x_heights
        .0 as i32
}

pub(super) fn line_thickness() -> i32 {
    scale_by_dpi(THICKNESS_LARGE, CURRENT_DEVICE.dpi) as i32
}

/// The centred text of a banner, and its black line on the side of the page.
pub(super) fn draw(
    fb: &mut dyn Framebuffer,
    rect: Rectangle,
    edge: Band,
    thickness: i32,
    text: &str,
    fonts: &mut Fonts,
) {
    let (mut line, mut paper) = (rect, rect);
    match edge {
        Band::Top => {
            line.min.y = line.max.y - thickness;
            paper.max.y = line.min.y;
        }
        Band::Bottom => {
            line.max.y = line.min.y + thickness;
            paper.min.y = line.max.y;
        }
    }
    fb.draw_rectangle(&paper, WHITE);
    fb.draw_rectangle(&line, BLACK);

    let font = font_from_style(fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi);
    let plan = text_plan(font, text, rect.width() as i32);
    let dx = (paper.width() as i32 - plan.width) / 2;
    let dy = (paper.height() as i32 - font.x_heights.0 as i32) / 2;
    font.render(
        fb,
        TEXT_NORMAL[1],
        &plan,
        pt!(paper.min.x + dx, paper.max.y - dy),
    );
}

fn banner_rect((width, height): (u32, u32), banner_height: i32, edge: Band) -> Rectangle {
    let (width, height) = (width as i32, height as i32);
    match edge {
        Band::Top => rect![0, 0, width, banner_height],
        Band::Bottom => rect![0, height - banner_height, width, height],
    }
}

/// The bar of `view` along that edge, and whether it has a black line of its own beside it. The
/// topmost child across the edge decides: a bar, told by its shape as each view has its own type
/// of bar, or a taller view that may draw a bar itself.
fn bar_rect(
    view: &dyn View,
    (width, height): (u32, u32),
    max_height: i32,
    edge: Band,
) -> Option<(Rectangle, bool)> {
    let (width, height) = (width as i32, height as i32);
    let child = view
        .children()
        .iter()
        .rev()
        .filter(|child| !child.is::<Notification>())
        .find(|child| {
            let rect = child.rect();
            let at_edge = match edge {
                Band::Top => rect.min.y == 0,
                Band::Bottom => rect.max.y == height,
            };
            at_edge && rect.min.x == 0 && rect.max.x == width
        })?;
    if child.rect().height() as i32 <= max_height {
        return Some((*child.rect(), true));
    }
    child.inner_bar(edge).map(|rect| (rect, false))
}

/// One line, cut by "…" one em short of each side.
fn text_plan(font: &mut Font, text: &str, banner_width: i32) -> RenderPlan {
    let max_width = banner_width - 2 * font.em() as i32;
    font.plan(text, Some(max_width), None)
}

pub fn wifi_connected(essid: &str) -> String {
    match essid.trim() {
        "" => "Wi-Fi connecté".to_string(),
        essid => format!("Wi-Fi connecté · {essid}"),
    }
}

fn layout(edge: Band, context: &mut Context) -> Rectangle {
    banner_rect(
        context.display.dims,
        banner_height(&mut context.fonts),
        edge,
    )
}

impl Notification {
    pub fn new(text: String, edge: Band, context: &mut Context) -> Notification {
        Notification {
            id: ID_FEEDER.next(),
            rect: layout(edge, context),
            children: Vec::new(),
            text,
            edge,
            has_line: true,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn edge(&self) -> Band {
        self.edge
    }
}

/// Called by the main loops before rendering: makes the banners of `view` match what is to be
/// shown.
pub fn update(view: &mut dyn View, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
    // Nothing is drawn over an intermission, and what arrives meanwhile is stale afterwards.
    if locate::<Intermission>(view).is_some() {
        context.notices.clear();
        return;
    }
    if let Some(name) = take_list_set_aside() {
        context
            .notices
            .push(format!("Liste des livres illisible, gardée dans {name}"));
    }
    if context.notices.advance(Instant::now()) {
        let hub = hub.clone();
        // Only wakes the loop up: `advance` reads the time again.
        thread::spawn(move || {
            for delay in [SHORT_DURATION, DURATION - SHORT_DURATION] {
                thread::sleep(delay);
                hub.send(Event::NoticeTimer).ok();
            }
        });
    }
    let message = context.notices.message().map(str::to_string);
    let level = context.notices.level().map(str::to_string);
    sync(view, Band::Bottom, message, rq, context);
    sync(view, Band::Top, level, rq, context);
}

fn sync(
    view: &mut dyn View,
    edge: Band,
    text: Option<String>,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    let shown = view
        .children()
        .iter()
        .enumerate()
        .find_map(|(index, child)| {
            child
                .downcast_ref::<Notification>()
                .filter(|n| n.edge == edge)
                .map(|n| (index, n.rect, Some(n.text.as_str()) == text.as_deref()))
        });
    let Some(text) = text else {
        if let Some((index, rect, _)) = shown {
            view.children_mut().remove(index);
            rq.add(RenderData::expose(rect, UpdateMode::Gui));
        }
        return;
    };
    let max_height = scale_by_dpi(SMALL_BAR_HEIGHT, CURRENT_DEVICE.dpi) as i32;
    let bar = bar_rect(view, context.display.dims, max_height, edge);
    let (rect, bar_has_line) = bar.unwrap_or_else(|| (layout(edge, context), false));
    if shown.is_some_and(|(_, old, same_text)| same_text && old == rect) {
        return;
    }
    let mut notification = Box::new(Notification::new(text, edge, context));
    notification.rect = rect;
    notification.has_line = !bar_has_line;
    rq.add(RenderData::new(notification.id, rect, UpdateMode::Gui));
    if let Some((index, old, same_text)) = shown {
        if old != rect {
            rq.add(RenderData::expose(old, UpdateMode::Gui));
        }
        if same_text {
            // What was opened above it stays above.
            view.children_mut()[index] = notification;
            return;
        }
        view.children_mut().remove(index);
    }
    view.children_mut().push(notification);
}

/// Before a sleep screen: empties the queue and takes the banners down.
pub fn dismiss(view: &mut dyn View, context: &mut Context) {
    context.notices.clear();
    view.children_mut()
        .retain(|child| !child.is::<Notification>());
}

impl View for Notification {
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

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        let line = if self.has_line { line_thickness() } else { 0 };
        draw(fb, self.rect, self.edge, line, &self.text, fonts);
    }

    fn resize(
        &mut self,
        _rect: Rectangle,
        _hub: &Hub,
        _rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        self.rect = layout(self.edge, context);
        self.has_line = true;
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
    use crate::font::FontOpener;
    use crate::view::filler::Filler;

    #[test]
    fn banners_span_an_edge_in_both_orientations() {
        assert_eq!(
            banner_rect((1264, 1680), 63, Band::Bottom),
            rect![0, 1617, 1264, 1680]
        );
        assert_eq!(
            banner_rect((1264, 1680), 63, Band::Top),
            rect![0, 0, 1264, 63]
        );
        assert_eq!(
            banner_rect((1680, 1264), 63, Band::Bottom),
            rect![0, 1201, 1680, 1264]
        );
        assert_eq!(
            banner_rect((1680, 1264), 63, Band::Top),
            rect![0, 0, 1680, 63]
        );
    }

    #[test]
    fn a_banner_covers_the_whole_bar_of_its_edge() {
        let (dims, full) = ((1264, 1680), rect![0, 0, 1264, 1680]);
        let bars = [rect![0, 0, 1264, 110], rect![0, 1570, 1264, 1680]];
        let some_bar = |rect| Some((rect, true));
        let mut view = Filler::new(full, WHITE);
        let find = |view: &Filler, edge| bar_rect(view, dims, 111, edge);
        for rect in [
            full,
            rect![0, 1200, 1264, 1680],
            rect![0, 1600, 600, 1680],
            rect![0, 1568, 1264, 1570],
        ] {
            view.children_mut().push(Box::new(Filler::new(rect, WHITE)));
        }
        assert_eq!(find(&view, Band::Top), None);
        assert_eq!(find(&view, Band::Bottom), None);
        for rect in bars {
            view.children_mut().push(Box::new(Filler::new(rect, WHITE)));
        }
        assert_eq!(find(&view, Band::Top), some_bar(bars[0]));
        assert_eq!(find(&view, Band::Bottom), some_bar(bars[1]));
        // Hidden by a view over the whole screen, which has none.
        view.children_mut().push(Box::new(Filler::new(full, WHITE)));
        assert_eq!(find(&view, Band::Top), None);
        assert_eq!(find(&view, Band::Bottom), None);
    }

    #[test]
    fn wifi_names_the_network_if_it_has_a_name() {
        assert_eq!(wifi_connected("Maison"), "Wi-Fi connecté · Maison");
        assert_eq!(wifi_connected(""), "Wi-Fi connecté");
        assert_eq!(wifi_connected("  "), "Wi-Fi connecté");
    }

    #[test]
    fn a_long_text_is_cut_inside_the_banner() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fonts/NotoSans-Regular.ttf"
        );
        let mut font = FontOpener::new().unwrap().open(path).unwrap();
        font.set_size(NORMAL_STYLE.size, 300);
        let short = text_plan(&mut font, "Wi-Fi", 1264);
        assert_eq!(short.width, font.plan("Wi-Fi", None, None).width);
        let long = "Synchronisation impossible ".repeat(20);
        let cut = text_plan(&mut font, &long, 1264);
        assert!(cut.width < 1264 && cut.width > 1000, "{}", cut.width);
    }
}
