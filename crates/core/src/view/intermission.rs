use super::sleep_status::SleepStatus;
use super::turn::{turned, Turn};
use super::{Bus, Event, Hub, Id, RenderData, RenderQueue, View, ID_FEEDER};
use crate::clock;
use crate::color::{TEXT_INVERTED_HARD, TEXT_NORMAL};
use crate::context::Context;
use crate::device::{Device, Orientation, CURRENT_DEVICE};
use crate::document::open;
use crate::font::{font_from_style, Fonts, DISPLAY_STYLE};
use crate::framebuffer::{Framebuffer, Pixmap, UpdateMode};
use crate::geom::Rectangle;
use crate::helpers::MutexExt;
use crate::metadata::{sort, BookQuery, SortMethod};
use crate::picture::Picture;
use crate::settings::{IntermKind, COVER_FILL_SPECIAL_PATH, COVER_SPECIAL_PATH, LOGO_SPECIAL_PATH};
use rand_core::{Rng, SeedableRng};
use rand_xoshiro::Xoroshiro128Plus;
use std::cell::Cell;
use std::fs::metadata;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::Mutex;
use walkdir::WalkDir;

// count of images in screensaver folder
static IMG_COUNT: Mutex<usize> = Mutex::new(0);
// shuffled vec of indices for screensaver images
static SHUFFLE: Mutex<Vec<usize>> = Mutex::new(Vec::new());
// rng for shuffling
static RNG: LazyLock<Mutex<Xoroshiro128Plus>> = LazyLock::new(|| {
    Mutex::new(Xoroshiro128Plus::seed_from_u64(
        clock::now().timestamp().as_nanosecond() as u64,
    ))
});

pub struct Intermission {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    message: Message,
    halt: bool,
    // The display rotation the screen is drawn at.
    rotation: i8,
    // The display rotation the screen is looked at: an image's own once drawn.
    looked_at: Cell<i8>,
}

pub enum Message {
    Text(String),
    Image { path: PathBuf, fill: bool },
}

impl Intermission {
    pub fn new(rect: Rectangle, kind: IntermKind, context: &Context) -> Intermission {
        let path = &context.settings.intermissions[kind];
        let message = match path.to_str() {
            Some(LOGO_SPECIAL_PATH) => Message::Text(kind.text().to_string()),
            Some(special @ (COVER_SPECIAL_PATH | COVER_FILL_SPECIAL_PATH)) => {
                // The book left open, finished or not, else the last one in progress.
                let open = context
                    .settings
                    .last_book
                    .as_ref()
                    .filter(|last| {
                        context.settings.resume_in_book && last.library == context.library.home
                    })
                    .and_then(|last| context.library.resume_book(&last.path));
                let book = open.or_else(|| {
                    let query = BookQuery {
                        reading: Some(true),
                        ..Default::default()
                    };
                    let (mut files, _) =
                        context
                            .library
                            .list(&context.library.home, Some(&query), false);
                    sort(&mut files, SortMethod::Opened, true);
                    files.into_iter().next()
                });
                if let Some(book) = book {
                    Message::Image {
                        path: context.library.home.join(&book.file.path),
                        fill: special == COVER_FILL_SPECIAL_PATH,
                    }
                } else {
                    Message::Text(kind.text().to_string())
                }
            }
            _ => {
                if let Ok(md) = metadata(path) {
                    if md.is_dir() {
                        let mut images: Vec<PathBuf> = Vec::new();
                        for entry in WalkDir::new(&path)
                            .min_depth(1)
                            .into_iter()
                            .filter_map(|e| e.ok())
                        {
                            if entry.is_hidden() {
                                continue;
                            }
                            let path = entry.path();
                            if path.extension().is_some_and(|e| {
                                ["png", "jpeg", "jpg"]
                                    .iter()
                                    .any(|image| e.eq_ignore_ascii_case(image))
                            }) {
                                images.push(path.to_path_buf());
                            }
                        }
                        let n = images.len();
                        if n > 0 {
                            let mut count = IMG_COUNT.locked();
                            let mut v = SHUFFLE.locked();
                            let mut rng = RNG.locked();
                            if *count != n || v.is_empty() {
                                *count = n;
                                *v = Vec::from_iter(0..n);
                                // https://en.wikipedia.org/wiki/Fisher%E2%80%93Yates_shuffle
                                for i in (1..n).rev() {
                                    let j = rng.next_u64() as usize % (i + 1);
                                    (v[j], v[i]) = (v[i], v[j]);
                                }
                            }
                            Message::Image {
                                path: images[v
                                    .pop()
                                    .expect("the shuffle was just refilled if it was empty")]
                                .clone(),
                                fill: false,
                            }
                        } else {
                            Message::Text(kind.text().to_string())
                        }
                    } else {
                        Message::Image {
                            path: path.clone(),
                            fill: false,
                        }
                    }
                } else {
                    Message::Text(kind.text().to_string())
                }
            }
        };
        Intermission {
            id: ID_FEEDER.next(),
            rect,
            children: Vec::new(),
            message,
            halt: kind == IntermKind::PowerOff,
            rotation: context.display.rotation,
            looked_at: Cell::new(context.display.rotation),
        }
    }

    /// Writes `text` in a banner along the bottom of the screen, and queues only the banner.
    pub fn show_status(&mut self, text: String, rq: &mut RenderQueue, fonts: &mut Fonts) {
        match self
            .children
            .first_mut()
            .and_then(|child| child.downcast_mut::<SleepStatus>())
        {
            Some(banner) => banner.set_text(text),
            None => {
                let turn = Turn::between(&CURRENT_DEVICE, self.looked_at.get(), self.rotation);
                self.children
                    .push(Box::new(SleepStatus::new(self.rect, turn, text, fonts)));
            }
        }
        let banner = &self.children[0];
        rq.add(RenderData::new(
            banner.id(),
            *banner.rect(),
            UpdateMode::Gui,
        ));
    }

    pub fn status(&self) -> Option<&str> {
        self.children
            .first()
            .and_then(|child| child.downcast_ref::<SleepStatus>())
            .map(SleepStatus::text)
    }
}

const LIGHT_LOGO: &str = "icons/reader-hub.svg";
const DARK_LOGO: &str = "icons/reader-hub-dark.svg";

/// The logo is drawn in its true colours, so its variant follows the background the screen
/// shows: black when power off draws white on black, or when night mode inverts the white.
/// Each SVG carries its own background, which fills the corners of the rounded square.
fn logo_path(halt: bool, inverted: bool) -> &'static str {
    if halt != inverted {
        DARK_LOGO
    } else {
        LIGHT_LOGO
    }
}

/// The logo, `side` pixels wide. A missing file leaves the text alone on the screen.
/// `side` is whole: a fractional edge would leave a white line around the dark logo.
fn logo_pixmap(path: impl AsRef<Path>, side: u32, samples: usize) -> Option<Pixmap> {
    let picture = Picture::from_file(path)?;
    let (width, height) = picture.dims();
    picture.render(side as f32 / width.max(height), samples)
}

/// The display rotation an image of size `dims` is looked at: `current` if the screen is
/// already in the image's orientation, portrait for a square one.
fn image_rotation(device: &Device, current: i8, (width, height): (f32, f32)) -> i8 {
    let (orientation, rotation) = if width > height {
        (Orientation::Landscape, device.from_canonical(1))
    } else {
        (Orientation::Portrait, device.startup_rotation())
    };
    if device.orientation(current) == orientation {
        current
    } else {
        rotation
    }
}

/// How far from its proportions a filled image may be stretched: beyond, it stays whole.
const MAX_STRETCH: f32 = 1.25;

/// The image or book cover at `path`, with the display rotation it is looked at, as large as `rect` allows once in its own
/// orientation, and turned to be drawn on a display at `rotation`. With `fill`, stretched
/// to all of `rect` if that takes no more than `MAX_STRETCH`.
fn image_pixmap(
    path: &Path,
    rect: Rectangle,
    rotation: i8,
    fill: bool,
    samples: usize,
) -> Option<(Pixmap, i8)> {
    let mut book = open(path);
    let picture = match book {
        Some(_) => None,
        None => Some(Picture::from_file(path)?),
    };
    let dims = match book.as_mut() {
        Some(doc) => doc.preview_dims()?,
        None => picture.as_ref()?.dims(),
    };
    let target = image_rotation(&CURRENT_DEVICE, rotation, dims);
    let turn = Turn::between(&CURRENT_DEVICE, target, rotation);
    let (mut width, mut height) = (rect.width() as f32, rect.height() as f32);
    if turn.swaps() {
        (width, height) = (height, width);
    }
    let mut pixmap = match book.as_mut() {
        Some(doc) => doc.preview_pixmap(width, height, samples)?,
        None => picture.as_ref()?.fit(width, height, samples)?,
    };
    // The larger of the two scales over the smaller, cross-multiplied to stay exact at the limit.
    let (across, down) = (width * dims.1, height * dims.0);
    let stretch = across.max(down) / across.min(down);
    let filled = fill && stretch <= MAX_STRETCH;
    if filled {
        pixmap = pixmap.stretched(width as u32, height as u32);
    }
    println!(
        "Sleep image {}: {}×{}, {}, stretch {:.2}, {}.",
        path.display(),
        dims.0,
        dims.1,
        if target == rotation {
            "not turned"
        } else {
            "turned"
        },
        stretch,
        if filled { "filled" } else { "whole" }
    );
    Some((
        if target == rotation {
            pixmap
        } else {
            turned(&pixmap, turn)
        },
        target,
    ))
}

/// The sleep screen keeps the input from the views beneath, but lets the background updates
/// through: dropped, they would leave a stale screen at wake-up, which only redraws.
fn captures(evt: &Event) -> bool {
    !matches!(evt, Event::ReaderHub(..) | Event::WifiChanged)
}

impl View for Intermission {
    fn handle_event(
        &mut self,
        evt: &Event,
        _hub: &Hub,
        _bus: &mut Bus,
        _rq: &mut RenderQueue,
        _context: &mut Context,
    ) -> bool {
        captures(evt)
    }

    fn render(&self, fb: &mut dyn Framebuffer, _rect: Rectangle, fonts: &mut Fonts) {
        let scheme = if self.halt {
            TEXT_INVERTED_HARD
        } else {
            TEXT_NORMAL
        };

        fb.draw_rectangle(&self.rect, scheme[0]);

        match self.message {
            Message::Text(ref text) => {
                let dpi = CURRENT_DEVICE.dpi;

                let font = font_from_style(fonts, &DISPLAY_STYLE, dpi);
                let padding = font.em() as i32;
                let max_width = self.rect.width() as i32 - 3 * padding;
                let mut plan = font.plan(text, None, None);

                // The logo's size and place, from the nominal font: the same under every text.
                let x_height = font.x_heights.0 as i32;

                if plan.width > max_width {
                    let scale = max_width as f32 / plan.width as f32;
                    let size = (scale * DISPLAY_STYLE.size as f32) as u32;
                    font.set_size(size, dpi);
                    plan = font.plan(text, None, None);
                }

                let dx = (self.rect.width() as i32 - plan.width) / 2;
                let dy = (self.rect.height() as i32) / 3;

                font.render(fb, scheme[1], &plan, pt!(dx, dy));

                let path = logo_path(self.halt, fb.inverted());
                let side = 4 * padding as u32 / 5;
                if let Some(pixmap) = logo_pixmap(path, side, CURRENT_DEVICE.color_samples()) {
                    let dx = (self.rect.width() as i32 - pixmap.width as i32) / 2;
                    let dy = dy + 2 * x_height;
                    let pt = self.rect.min + pt!(dx, dy);

                    fb.draw_pixmap(&pixmap, pt);
                    if fb.inverted() {
                        fb.invert_region(&(pixmap.rect() + pt));
                    }
                }
            }
            Message::Image { ref path, fill } => {
                if let Some((pixmap, looked_at)) = image_pixmap(
                    path,
                    self.rect,
                    self.rotation,
                    fill,
                    CURRENT_DEVICE.color_samples(),
                ) {
                    self.looked_at.set(looked_at);
                    let dx = (self.rect.width() as i32 - pixmap.width as i32) / 2;
                    let dy = (self.rect.height() as i32 - pixmap.height as i32) / 2;
                    let pt = self.rect.min + pt!(dx, dy);
                    fb.draw_pixmap(&pixmap, pt);
                    if fb.inverted() {
                        let rect = pixmap.rect() + pt;
                        fb.invert_region(&rect);
                    }
                } else {
                    eprintln!("Can't show image {}.", path.display());
                }
            }
        }
    }

    fn might_rotate(&self) -> bool {
        false
    }

    // Its status banner is a child, and it still draws itself.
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
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::battery::FakeBattery;
    use crate::color::{Color, BLACK, WHITE};
    use crate::font::{FontFamily, FontOpener, NORMAL_STYLE};
    use crate::framebuffer::UpdateMode;
    use crate::frontlight::LightLevels;
    use crate::gesture::GestureEvent;
    use crate::library::Library;
    use crate::metadata::ReaderInfo;
    use crate::reader_hub::test_support::TempDir;
    use crate::reader_hub::worker::{Notice, StatusLine};
    use crate::settings::{LastBook, Settings};
    use crate::view::filler::Filler;
    use crate::view::{process_render_queue, render};
    use crate::wifi::{Radio, WifiManager, WifiMode};
    use rustc_hash::FxHashMap;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn asleep_in_a_finished_book_its_cover_shows() {
        let dir = TempDir::new("sleep-finished-cover");
        let mut context = context(&dir);
        fs::write(context.library.home.join("open.epub"), "finished").unwrap();
        fs::write(context.library.home.join("other.epub"), "in progress").unwrap();
        context.library.import(&Settings::default().import);
        for (name, finished) in [("open.epub", true), ("other.epub", false)] {
            let reader = ReaderInfo {
                finished,
                ..Default::default()
            };
            context.library.sync_reader_info(name, &reader);
        }
        let shown = |context: &Context| match Intermission::new(
            context.fb.rect(),
            IntermKind::Suspend,
            context,
        )
        .message
        {
            Message::Image { path, .. } => path.file_name().unwrap().to_owned(),
            _ => panic!("no cover"),
        };

        context.settings.last_book = Some(LastBook {
            library: context.library.home.clone(),
            path: PathBuf::from("open.epub"),
        });
        context.settings.resume_in_book = true;
        assert_eq!(shown(&context), "open.epub");
        // Back on the shelf, the book in progress.
        context.settings.resume_in_book = false;
        assert_eq!(shown(&context), "other.epub");
    }

    #[test]
    fn a_folder_of_sleep_images_shows_png_and_jpeg_in_any_case() {
        let dir = TempDir::new("sleep-folder");
        let images = dir.join("images");
        fs::create_dir_all(images.join("sub")).unwrap();
        let shown = ["a.png", "b.JPEG", "sub/c.Jpg"];
        for name in shown.iter().chain(&["d.gif", "e.png.bak", "png", ".f.png"]) {
            fs::write(images.join(name), "").unwrap();
        }
        let mut context = context(&dir.join("library"));
        context.settings.intermissions = toml::from_str(&format!(
            "suspend = '{}'\npower-off = ''\nshare = ''",
            images.display()
        ))
        .unwrap();

        let mut paths: Vec<_> = (0..shown.len())
            .map(|_| {
                let view = Intermission::new(context.fb.rect(), IntermKind::Suspend, &context);
                match view.message {
                    Message::Image { path, .. } => path,
                    _ => panic!("no image"),
                }
            })
            .collect();
        paths.sort();
        assert_eq!(paths, shown.map(|name| images.join(name)));
    }

    #[test]
    fn background_updates_pass_the_sleep_screen() {
        assert!(!captures(&Event::WifiChanged));
        assert!(!captures(&Event::ReaderHub(Notice::Status(
            StatusLine::Unreachable
        ))));
        assert!(captures(&Event::Gesture(GestureEvent::Tap(pt!(0, 0)))));
    }

    #[test]
    fn the_logo_matches_the_background_seen_on_screen() {
        assert_eq!(logo_path(false, false), LIGHT_LOGO);
        assert_eq!(logo_path(true, false), DARK_LOGO);
        assert_eq!(logo_path(false, true), DARK_LOGO);
        assert_eq!(logo_path(true, true), LIGHT_LOGO);
    }

    #[test]
    fn the_logo_fills_whole_pixels_up_to_its_edge() {
        for (path, background) in [(LIGHT_LOGO, 255), (DARK_LOGO, 0)] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(path);
            for side in [37, 101, 131] {
                let pixmap = logo_pixmap(&path, side, 1).expect("logo renders");
                assert_eq!(
                    (pixmap.width, pixmap.height),
                    (side, side),
                    "{}",
                    path.display()
                );
                // The bottom-right corner is where a fractional side leaves its line.
                assert_eq!(
                    pixmap.get_pixel(side - 1, side - 1).gray(),
                    background,
                    "{} corner",
                    path.display()
                );
                let edge = pixmap.get_pixel(side - 1, side / 2).gray();
                assert!(edge != 255 && edge != 0, "{} edge {}", path.display(), edge);
            }
        }
    }

    #[test]
    fn an_image_picks_its_own_orientation() {
        for product in ["monza", "storm", "cadmus"] {
            let device = Device::new(product);
            let portrait = device.startup_rotation();
            let landscape = device.from_canonical(1);
            for current in 0..4 {
                let is_portrait = device.orientation(current) == Orientation::Portrait;
                let tall = image_rotation(&device, current, (2.0, 3.0));
                let wide = image_rotation(&device, current, (3.0, 2.0));
                assert_eq!(tall, if is_portrait { current } else { portrait });
                assert_eq!(wide, if is_portrait { landscape } else { current });
                assert_eq!(image_rotation(&device, current, (2.0, 2.0)), tall);
            }
        }
    }

    #[test]
    fn a_tall_image_fills_the_height_of_a_portrait_screen_even_in_landscape() {
        // 20×30, one grey per quadrant.
        let quadrants = Pixmap {
            width: 2,
            height: 2,
            samples: 1,
            data: vec![30, 90, 150, 210],
        };
        let path =
            std::env::temp_dir().join(format!("plato-intermission-{}.png", std::process::id()));
        let mut encoder = crate::png::Encoder::new(std::fs::File::create(&path).unwrap(), 20, 30);
        encoder.set_color(crate::png::ColorType::Grayscale);
        encoder.set_depth(crate::png::BitDepth::Eight);
        let data: Vec<u8> = (0..30)
            .flat_map(|y| (0..20).map(move |x| (x, y)))
            .map(|(x, y)| quadrants.data[2 * (y / 15) + x / 10])
            .collect();
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&data)
            .unwrap();

        let portrait = CURRENT_DEVICE.startup_rotation();
        let landscape = CURRENT_DEVICE.from_canonical(1);
        let greys = |pixmap: &Pixmap| {
            let (w, h) = (pixmap.width, pixmap.height);
            [(1, 1), (3, 1), (1, 3), (3, 3)]
                .map(|(x, y)| pixmap.get_pixel(x * w / 4, y * h / 4).gray())
        };

        let (pixmap, _) = image_pixmap(&path, rect![0, 0, 400, 300], landscape, false, 1).unwrap();
        assert_eq!(pixmap.width, 400);
        assert!(
            (266..=268).contains(&pixmap.height),
            "height {}",
            pixmap.height
        );
        let expected = turned(
            &quadrants,
            Turn::between(&CURRENT_DEVICE, portrait, landscape),
        );
        assert_ne!(expected.data, quadrants.data);
        assert_eq!(greys(&pixmap).to_vec(), expected.data);

        let (pixmap, _) = image_pixmap(&path, rect![0, 0, 300, 400], portrait, false, 1).unwrap();
        assert!(
            (266..=268).contains(&pixmap.width),
            "width {}",
            pixmap.width
        );
        assert_eq!(pixmap.height, 400);
        assert_eq!(greys(&pixmap).to_vec(), quadrants.data);

        std::fs::remove_file(path).unwrap();
    }

    /// The size `image_pixmap` gives a plain grey PNG of `width` × `height`.
    fn drawn_size(
        width: u32,
        height: u32,
        rect: Rectangle,
        rotation: i8,
        fill: bool,
    ) -> (u32, u32) {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "plato-fill-{}-{}.png",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let pixmap = Pixmap {
            width,
            height,
            samples: 1,
            data: vec![128; (width * height) as usize],
        };
        pixmap.save(path.to_str().unwrap()).unwrap();
        let (drawn, _) = image_pixmap(&path, rect, rotation, fill, 1).unwrap();
        std::fs::remove_file(path).unwrap();
        (drawn.width, drawn.height)
    }

    #[test]
    fn a_filled_cover_has_the_exact_size_of_the_screen() {
        let portrait = CURRENT_DEVICE.startup_rotation();
        let landscape = CURRENT_DEVICE.from_canonical(1);
        let screen = rect![0, 0, 300, 400];
        // 240×256 is at the limit: 1.25.
        for (width, height) in [(185, 300), (240, 300), (225, 300), (240, 256)] {
            assert_eq!(
                drawn_size(width, height, screen, portrait, true),
                (300, 400),
                "{}×{}",
                width,
                height
            );
        }
        assert_eq!(
            drawn_size(185, 300, rect![0, 0, 400, 300], landscape, true),
            (400, 300)
        );
    }

    #[test]
    fn a_cover_too_far_from_the_screen_stays_whole() {
        let portrait = CURRENT_DEVICE.startup_rotation();
        let screen = rect![0, 0, 300, 400];
        let (width, height) = drawn_size(300, 300, screen, portrait, true);
        assert_eq!(width, 300);
        assert!((299..=301).contains(&height), "height {}", height);
        let (width, height) = drawn_size(100, 300, screen, portrait, true);
        assert_eq!(height, 400);
        assert!((133..=134).contains(&width), "width {}", width);
    }

    #[test]
    fn without_fill_nothing_is_distorted() {
        let portrait = CURRENT_DEVICE.startup_rotation();
        let (width, height) = drawn_size(185, 300, rect![0, 0, 300, 400], portrait, false);
        assert_eq!(height, 400);
        assert!((246..=248).contains(&width), "width {}", width);
    }

    const WIDTH: i32 = 1264;
    const HEIGHT: i32 = 1680;
    const UNTOUCHED: Color = Color::Gray(0x4d);

    /// Opened by absolute path: other tests read files relative to the crate.
    fn fonts() -> Fonts {
        let opener = FontOpener::new().unwrap();
        let open = |name: &str| {
            opener
                .open(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../fonts")
                        .join(name),
                )
                .unwrap()
        };
        let family = || FontFamily {
            regular: open("NotoSans-Regular.ttf"),
            italic: open("NotoSans-Italic.ttf"),
            bold: open("NotoSans-Bold.ttf"),
            bold_italic: open("NotoSans-BoldItalic.ttf"),
        };
        Fonts {
            sans_serif: family(),
            serif: family(),
            monospace: family(),
            keyboard: open("VarelaRound-Regular.ttf"),
            display: open("Cormorant-Regular.ttf"),
        }
    }

    fn sleep_screen(message: Message) -> Intermission {
        let rotation = CURRENT_DEVICE.startup_rotation();
        Intermission {
            id: ID_FEEDER.next(),
            rect: rect![0, 0, WIDTH, HEIGHT],
            children: Vec::new(),
            message,
            halt: false,
            rotation,
            looked_at: Cell::new(rotation),
        }
    }

    /// Draws what `render` draws for `id` alone, over an untouched screen.
    fn drawn(view: &Intermission, id: Id, fonts: &mut Fonts) -> Pixmap {
        drawn_over(view, id, fonts, UNTOUCHED)
    }

    /// The same, over a screen filled with `under`.
    fn drawn_over(view: &Intermission, id: Id, fonts: &mut Fonts, under: Color) -> Pixmap {
        let mut fb = Pixmap::new(WIDTH as u32, HEIGHT as u32, 1);
        fb.draw_rectangle(&view.rect, under);
        let mut ids = FxHashMap::default();
        ids.insert(id, vec![view.rect]);
        render(
            view,
            false,
            &ids,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut fb,
            fonts,
            &mut Vec::new(),
        );
        fb
    }

    #[test]
    fn the_status_is_drawn_without_the_screen_around_it() {
        let mut fonts = fonts();
        let mut screen = sleep_screen(Message::Text("En veille".to_string()));
        assert_eq!(screen.status(), None);
        let mut rq = RenderQueue::new();
        screen.show_status("Synchronisation…".to_string(), &mut rq, &mut fonts);
        let banner = *screen.child(0).rect();
        let height = 3 * font_from_style(&mut fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi)
            .x_heights
            .0 as i32;
        assert_eq!(banner, rect![0, HEIGHT - height, WIDTH, HEIGHT]);

        let fb = drawn(&screen, screen.child(0).id(), &mut fonts);
        // An antialiased letter can take any grey, `UNTOUCHED` included: inside the banner,
        // what is drawn is what does not depend on the screen underneath.
        let id = screen.child(0).id();
        let other = drawn_over(&screen, id, &mut fonts, Color::Gray(0xb2));
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let pixel = fb.get_pixel(x as u32, y as u32);
                if banner.includes(pt!(x, y)) {
                    assert_eq!(pixel, other.get_pixel(x as u32, y as u32), "{x}, {y}");
                } else {
                    assert_eq!(pixel, UNTOUCHED, "{x}, {y}");
                }
            }
        }
        assert_eq!(fb.get_pixel(0, banner.min.y as u32), BLACK, "the line");
        assert_eq!(fb.get_pixel(0, HEIGHT as u32 - 1), WHITE);
        assert_eq!(fb.get_pixel(WIDTH as u32 - 1, HEIGHT as u32 - 1), WHITE);
        assert!(
            (0..WIDTH).any(|x| fb.get_pixel(x as u32, (HEIGHT - height / 2) as u32) != WHITE),
            "text"
        );

        // Queued for itself, the screen is drawn whole, banner included.
        let fb = drawn(&screen, screen.id(), &mut fonts);
        assert_eq!(fb.get_pixel(0, 0), WHITE);
        assert_eq!(fb.get_pixel(0, banner.min.y as u32), BLACK);
    }

    #[test]
    fn a_new_status_replaces_the_one_shown() {
        let mut fonts = fonts();
        let mut screen = sleep_screen(Message::Text("En veille".to_string()));
        let mut rq = RenderQueue::new();
        screen.show_status("Synchronisation…".to_string(), &mut rq, &mut fonts);
        let (id, rect) = (screen.child(0).id(), *screen.child(0).rect());
        screen.show_status("Jeton refusé".to_string(), &mut rq, &mut fonts);
        assert_eq!(screen.len(), 1);
        assert_eq!((screen.child(0).id(), *screen.child(0).rect()), (id, rect));
        assert_eq!(screen.status(), Some("Jeton refusé"));
        let queued: Vec<_> = rq
            .iter()
            .flat_map(|(&(mode, _), pairs)| pairs.iter().map(move |&pair| (mode, pair)))
            .collect();
        assert_eq!(queued, [(UpdateMode::Gui, (Some(id), rect)); 2]);
    }

    #[test]
    fn a_status_too_long_for_the_screen_is_cut() {
        let mut fonts = fonts();
        let mut screen = sleep_screen(Message::Text("En veille".to_string()));
        screen.show_status("m".repeat(200), &mut RenderQueue::new(), &mut fonts);
        let banner = *screen.child(0).rect();
        let fb = drawn(&screen, screen.child(0).id(), &mut fonts);
        let margin = font_from_style(&mut fonts, &NORMAL_STYLE, CURRENT_DEVICE.dpi).em() as i32 / 2;
        // Below the line.
        for y in banner.min.y + 8..banner.max.y {
            for x in (0..margin).chain(WIDTH - margin..WIDTH) {
                assert_eq!(fb.get_pixel(x as u32, y as u32), WHITE, "{x}, {y}");
            }
        }
    }

    #[test]
    fn the_status_lies_at_the_bottom_of_a_cover_turned_on_the_screen() {
        // A wide cover on a portrait screen.
        let path = std::env::temp_dir().join(format!("plato-status-{}.png", std::process::id()));
        Pixmap {
            width: 30,
            height: 20,
            samples: 1,
            data: vec![128; 600],
        }
        .save(path.to_str().unwrap())
        .unwrap();
        let mut fonts = fonts();
        let mut screen = sleep_screen(Message::Image {
            path: path.clone(),
            fill: false,
        });
        drawn(&screen, screen.id(), &mut fonts);
        screen.show_status(
            "Synchronisation…".to_string(),
            &mut RenderQueue::new(),
            &mut fonts,
        );
        let banner = *screen.child(0).rect();
        assert_eq!(banner.height() as i32, HEIGHT, "{banner}");
        assert!(banner.min.x == 0 || banner.max.x == WIDTH, "{banner}");
        std::fs::remove_file(path).unwrap();
    }

    pub(crate) fn context(library: &Path) -> Context {
        let wifi = WifiManager::new(
            WifiMode::OnDemand,
            Duration::from_secs(180),
            Radio::Off,
            Instant::now(),
        )
        .0;
        Context::new(
            Box::new(Pixmap::new(WIDTH as u32, HEIGHT as u32, 1)),
            None,
            Library::new(library).unwrap(),
            Settings::default(),
            fonts(),
            Box::new(FakeBattery::new()),
            Box::new(LightLevels::default()),
            wifi,
        )
    }

    /// The rectangles the screen is told to update for what `rq` holds.
    fn updated(view: &dyn View, mut rq: RenderQueue, context: &mut Context) -> Vec<Rectangle> {
        let mut updating = Vec::new();
        process_render_queue(view, &mut rq, context, &mut updating);
        updating.iter().map(|update| update.rect).collect()
    }

    fn queued(data: RenderData) -> RenderQueue {
        let mut rq = RenderQueue::new();
        rq.add(data);
        rq
    }

    #[test]
    fn nothing_but_the_sleep_screen_is_drawn_under_it() {
        let dir = crate::reader_hub::test_support::TempDir::new("under-sleep-screen");
        let mut context = context(&dir);
        let screen = rect![0, 0, WIDTH, HEIGHT];
        let corner = rect![0, 0, 100, 100];
        let ordinary = Filler::new(corner, WHITE);
        let ordinary_id = ordinary.id();
        let mut sleep = sleep_screen(Message::Text("En veille".to_string()));
        let sleep_id = sleep.id();
        sleep.show_status(
            "Synchronisation…".to_string(),
            &mut RenderQueue::new(),
            &mut context.fonts,
        );
        let (banner_id, banner) = (sleep.child(0).id(), *sleep.child(0).rect());
        let mut root = Filler::new(screen, WHITE);
        root.children_mut().push(Box::new(ordinary));
        root.children_mut().push(Box::new(sleep));

        let ordinary = RenderData::new(ordinary_id, corner, UpdateMode::Gui);
        assert_eq!(updated(&root, queued(ordinary), &mut context), []);
        assert_eq!(
            updated(
                &root,
                queued(RenderData::expose(screen, UpdateMode::Full)),
                &mut context
            ),
            []
        );
        let data = RenderData::new(sleep_id, screen, UpdateMode::Full);
        assert_eq!(updated(&root, queued(data), &mut context), [screen]);
        let data = RenderData::new(banner_id, banner, UpdateMode::Gui);
        assert_eq!(updated(&root, queued(data), &mut context), [banner]);

        // Woken: the expose draws what lies beneath.
        root.children_mut().pop();
        let expose = RenderData::expose(screen, UpdateMode::Full);
        assert_eq!(updated(&root, queued(expose), &mut context), [corner]);
    }

    #[test]
    fn a_missing_logo_gives_no_pixmap() {
        assert!(logo_pixmap("icons/missing.svg", 131, 1).is_none());
    }
}
