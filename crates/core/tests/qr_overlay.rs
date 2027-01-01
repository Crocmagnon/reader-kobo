use plato_core::color::{Color, GRAY08};
use plato_core::font::Fonts;
use plato_core::framebuffer::{Framebuffer, Pixmap};
use plato_core::geom::{Point, Rectangle};
use plato_core::reader_hub::qr::QrOverlay;
use plato_core::view::{render, RenderQueue, View};
use rustc_hash::FxHashMap;

/// The overlay has a child (its button): it must still draw its own white background, QR code
/// and URL under it.
#[test]
fn overlay_with_its_button_draws_the_qr_code() {
    std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let mut fonts = Fonts::load().unwrap();
    let rect = Rectangle::new(Point::new(0, 0), Point::new(1264, 1680));
    let qr = QrOverlay::new(rect, "https://example.org".into(), &mut RenderQueue::new());
    let mut fb = Pixmap::new(1264, 1680, 1);
    fb.draw_rectangle(&rect, GRAY08);
    let mut ids = FxHashMap::default();
    ids.insert(qr.id(), vec![rect]);
    render(
        &qr,
        false,
        &ids,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut fb,
        &mut fonts,
        &mut Vec::new(),
    );
    // 25 modules + quiet zones in 1264 px: 38 px a module, the code starts at x = y = 157.
    assert_eq!(fb.get_pixel(10, 10), Color::Gray(0xff), "white background");
    assert_eq!(
        fb.get_pixel(170, 170),
        Color::Gray(0x00),
        "top-left finder pattern"
    );
}

/// Too long for a QR code: the overlay still opens, with the URL and its button.
#[test]
fn url_too_long_for_a_qr_code_still_shows_the_overlay() {
    std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let mut fonts = Fonts::load().unwrap();
    let rect = Rectangle::new(Point::new(0, 0), Point::new(1264, 1680));
    let url = format!("https://example.org/{}", "a".repeat(3000));
    let qr = QrOverlay::new(rect, url, &mut RenderQueue::new());
    let mut fb = Pixmap::new(1264, 1680, 1);
    fb.draw_rectangle(&rect, GRAY08);
    let mut ids = FxHashMap::default();
    ids.insert(qr.id(), vec![rect]);
    render(
        &qr,
        false,
        &ids,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut fb,
        &mut fonts,
        &mut Vec::new(),
    );
    assert_eq!(fb.get_pixel(10, 10), Color::Gray(0xff), "white background");
    assert_eq!(qr.children().len(), 1, "the button");
    assert!(
        (0..800).any(|y| (0..1264).any(|x| fb.get_pixel(x, y) == Color::Gray(0x00))),
        "text drawn"
    );
}
