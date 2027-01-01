//! The images of a book and the icons of the interface: raster images through `image`, SVG
//! through `resvg`.
//!
//! Sizes are in points, not pixels: the layout, and with it what a page holds, depends on them.

use crate::framebuffer::Pixmap;
use image::metadata::Orientation;
use image::{imageops, DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader};
use percent_encoding::percent_decode_str;
use resvg::{tiny_skia, usvg};
use std::collections::HashMap;
use std::io::Cursor;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::LazyLock;
use std::sync::{Arc, Mutex};

/// What an image may take once decoded, and a rendering once scaled: past it the image is left
/// out rather than the e-reader running out of memory.
const MAX_DECODED_BYTES: u64 = 160 * 1024 * 1024;
const MAX_RENDERED_PIXELS: u64 = 16 * 1024 * 1024;

const FONTS_DIRNAME: &str = "fonts";

pub struct Picture {
    path: String,
    data: Vec<u8>,
    kind: Kind,
    dims: (f32, f32),
}

enum Kind {
    Raster {
        format: ImageFormat,
        orientation: Orientation,
    },
    /// The files of the book the SVG links to, by their `href`.
    Svg {
        linked: HashMap<String, Arc<Vec<u8>>>,
        /// No `viewBox` to fit in the size: drawn at one point per unit from the corner.
        unscaled: bool,
    },
}

impl Picture {
    /// Reads the size of an image without decoding it. `path` is where `data` comes from, and
    /// `fetch` reads the files an SVG links to, relative to it.
    pub fn open(
        path: &str,
        data: Vec<u8>,
        fetch: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Option<Picture> {
        guarded(move || match image::guess_format(&data) {
            Ok(format) => open_raster(path, format, data),
            Err(_) => open_svg(path, data, fetch),
        })
    }

    /// An image file of its own, which links to nothing.
    pub fn from_file<P: AsRef<Path>>(path: P) -> Option<Picture> {
        let data = std::fs::read(path.as_ref()).ok()?;
        Picture::open(&path.as_ref().to_string_lossy(), data, &mut |_| None)
    }

    pub fn dims(&self) -> (f32, f32) {
        self.dims
    }

    /// The image at `scale` pixels per point, gray or RGB, on a white background.
    pub fn render(&self, scale: f32, samples: usize) -> Option<Pixmap> {
        // MuPDF's rounding, which the sizes computed by the layout expect.
        let side = |points: f32| (points * scale - 0.001).ceil();
        let (width, height) = (side(self.dims.0), side(self.dims.1));
        if !(width >= 1.0 && height >= 1.0) || width * height > MAX_RENDERED_PIXELS as f32 {
            return None;
        }
        let (width, height) = (width as u32, height as u32);
        guarded(|| match self.kind {
            Kind::Raster {
                format,
                orientation,
            } => render_raster(self, format, orientation, width, height, samples),
            Kind::Svg {
                ref linked,
                unscaled,
            } => {
                let size = (!unscaled).then_some(self.dims);
                render_svg(self, linked, size, scale, width, height, samples)
            }
        })
    }

    /// The image as large as `width` × `height` allow.
    pub fn fit(&self, width: f32, height: f32, samples: usize) -> Option<Pixmap> {
        self.render((width / self.dims.0).min(height / self.dims.1), samples)
    }
}

/// A damaged file must not take the reader down, whatever the decoder does with it.
fn guarded<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    panic::catch_unwind(AssertUnwindSafe(f)).ok().flatten()
}

fn reader(data: &[u8], format: ImageFormat) -> ImageReader<Cursor<&[u8]>> {
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    reader
}

fn open_raster(path: &str, format: ImageFormat, data: Vec<u8>) -> Option<Picture> {
    let (width, height) = reader(&data, format).into_dimensions().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let (orientation, resolution) = match format {
        ImageFormat::Jpeg => jpeg_header(&data),
        ImageFormat::Png => (1, png_resolution(&data)),
        ImageFormat::Gif => (1, gif_resolution(&data)),
        _ => (1, (96, 96)),
    };
    let (xres, yres) = sane_resolution(resolution);
    let dims = (
        width as f32 * 72.0 / xres as f32,
        height as f32 * 72.0 / yres as f32,
    );
    let orientation = Orientation::from_exif(orientation).unwrap_or(Orientation::NoTransforms);
    let dims = if swaps_sides(orientation) {
        (dims.1, dims.0)
    } else {
        dims
    };
    Some(Picture {
        path: path.to_string(),
        data,
        kind: Kind::Raster {
            format,
            orientation,
        },
        dims,
    })
}

fn swaps_sides(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

// The resolution rules below are MuPDF's (`load-jpeg.c`, `load-png.c`, `load-gif.c`,
// `fz_image_resolution`), so that an image keeps the size it had when books were laid out with it.

fn sane_resolution((mut x, mut y): (i64, i64)) -> (i64, i64) {
    const SANE: i64 = 72;
    const INSANE: i64 = 4800;
    if x < 0 || y < 0 || (x == 0 && y == 0) {
        return (SANE, SANE);
    }
    if x == 0 {
        x = y;
    } else if y == 0 {
        y = x;
    }
    let out = |v: i64| !(SANE..=INSANE).contains(&v);
    if out(x) || out(y) {
        if x < y {
            (x, y) = (SANE, y * SANE / x);
        } else {
            (x, y) = (x * SANE / y, SANE);
        }
        if x == y || out(x) || out(y) {
            return (SANE, SANE);
        }
    }
    (x, y)
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// The EXIF orientation and the resolution of a JPEG. MuPDF reads EXIF and Photoshop's block
/// only when it comes before the other application segments it looks at.
fn jpeg_header(data: &[u8]) -> (u8, (i64, i64)) {
    let mut jfif = (0, 0);
    let mut first: Option<(u8, &[u8])> = None;
    let mut at = 2;
    while let (Some(&0xff), Some(&marker)) = (data.get(at), data.get(at + 1)) {
        if marker == 0xff {
            at += 1;
            continue;
        }
        if marker == 0xda {
            break;
        }
        let Some(len) = be16(data, at + 2).map(usize::from) else {
            break;
        };
        let Some(segment) = data.get(at + 4..at + 2 + len) else {
            break;
        };
        match marker {
            0xe0 if segment.starts_with(b"JFIF\0") && segment.len() >= 12 => {
                let density = |at| be16(segment, at).map_or(0, i64::from);
                jfif = match segment[7] {
                    1 => (density(8), density(10)),
                    2 => (density(8) * 254 / 100, density(10) * 254 / 100),
                    _ => (0, 0),
                };
            }
            0xe1 | 0xe2 | 0xed => {
                first.get_or_insert((marker, segment));
            }
            _ => (),
        }
        at += 2 + len;
    }
    let (mut orientation, mut resolution) = (1, None);
    match first {
        Some((0xe1, segment)) => (orientation, resolution) = exif(segment),
        Some((0xed, segment)) => resolution = photoshop_resolution(segment),
        _ => (),
    }
    let (x, y) = resolution.unwrap_or(jfif);
    let or_default = |v| if v <= 0 { 96 } else { v };
    (orientation, (or_default(x), or_default(y)))
}

fn exif(segment: &[u8]) -> (u8, Option<(i64, i64)>) {
    let none = (1, None);
    let Some(tiff) = segment.strip_prefix(b"Exif\0\0") else {
        return none;
    };
    let big = match tiff.get(..4) {
        Some(b"MM\0*") => true,
        Some(b"II*\0") => false,
        _ => return none,
    };
    let read = |at: usize, len: usize| -> Option<u32> {
        let bytes = tiff.get(at..at.checked_add(len)?)?;
        let mut value = 0;
        for i in 0..len {
            value = value << 8 | u32::from(bytes[if big { i } else { len - 1 - i }]);
        }
        Some(value)
    };
    let Some(ifd) = read(4, 4).map(|v| v as usize) else {
        return none;
    };
    let (mut orientation, mut x, mut y, mut unit) = (1, 0.0f32, 0.0f32, 0);
    for index in 0..read(ifd, 2).unwrap_or(0) as usize {
        let entry = ifd + 2 + 12 * index;
        let (Some(tag), Some(kind), Some(value)) =
            (read(entry, 2), read(entry + 2, 2), read(entry + 8, 4))
        else {
            break;
        };
        let rational = || {
            let at = value as usize;
            Some(read(at, 4)? as f32 / read(at.checked_add(4)?, 4)? as f32)
        };
        match (tag, kind) {
            (0x112, 3) => orientation = read(entry + 8, 2).unwrap_or(1).min(255) as u8,
            (0x11a, 5) => x = rational().unwrap_or(0.0),
            (0x11b, 5) => y = rational().unwrap_or(0.0),
            (0x128, 3) => unit = read(entry + 8, 2).unwrap_or(0),
            _ => (),
        }
    }
    let valid = |v: f32| v > 0.0 && v < i32::MAX as f32;
    let resolution = (valid(x) && valid(y)).then(|| match unit {
        2 => (x as i64, y as i64),
        3 => ((x * 254.0 / 100.0) as i64, (y * 254.0 / 100.0) as i64),
        _ => (0, 0),
    });
    (orientation, resolution)
}

fn photoshop_resolution(segment: &[u8]) -> Option<(i64, i64)> {
    if segment.len() < 42 || !segment.starts_with(b"Photoshop 3.0\0") {
        return None;
    }
    let mut blocks = &segment[14..];
    while blocks.len() > 12 && blocks.starts_with(b"8BIM") {
        let id = be16(blocks, 4)?;
        // MuPDF's mistake, kept for the sizes it gave: the length byte of the block's name and
        // the byte after it are read as one length, so a named block leads the search astray.
        let start = (12 + usize::from(be16(blocks, 6)?)) & !1;
        let size = be32(blocks, start - 4)? as usize;
        if size > blocks.len().checked_sub(start)? {
            return None;
        }
        if id == 0x03ed && size == 16 {
            // Fixed point, 16.16.
            return Some((
                i64::from(be16(blocks, start)?),
                i64::from(be16(blocks, start + 8)?),
            ));
        }
        blocks = blocks.get(start + size + (size & 1)..)?;
    }
    None
}

fn png_resolution(data: &[u8]) -> (i64, i64) {
    let mut at = 8;
    while let (Some(len), Some(kind)) = (be32(data, at), data.get(at + 4..at + 8)) {
        if kind == b"IDAT" {
            break;
        }
        if kind == b"pHYs" && data.get(at + 16) == Some(&1) {
            // MuPDF takes the horizontal resolution for both.
            let x = (i64::from(be32(data, at + 8).unwrap_or(0)) * 254 + 5000) / 10000;
            return (x, x);
        }
        at += 12 + len as usize;
    }
    (96, 96)
}

fn gif_resolution(data: &[u8]) -> (i64, i64) {
    match data.get(12) {
        Some(&aspect) if aspect != 0 => (96, ((f32::from(aspect) + 15.0) / 64.0 * 96.0) as i64),
        _ => (96, 96),
    }
}

/// MuPDF's gray of an sRGB color: the luminance of the light, which is much brighter than a
/// weighted sum of the samples for saturated colors.
fn gray(r: u8, g: u8, b: u8) -> u8 {
    if r == g && g == b {
        return r;
    }
    static LINEAR: LazyLock<[u32; 256]> = LazyLock::new(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            let linear = if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
            (linear * 65535.0).round() as u32
        })
    });
    static ENCODED: LazyLock<[u8; 4096]> = LazyLock::new(|| {
        std::array::from_fn(|i| {
            let v = (i as f32 + 0.5) / 4096.0;
            let encoded = if v <= 0.0031308 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (encoded * 255.0).round() as u8
        })
    });
    let luminance =
        (2225 * LINEAR[r as usize] + 7169 * LINEAR[g as usize] + 606 * LINEAR[b as usize]) / 10000;
    ENCODED[(luminance >> 4) as usize]
}

fn on_white(value: u8, alpha: u8) -> u8 {
    let (value, alpha) = (u32::from(value), u32::from(alpha));
    ((value * alpha + 255 * (255 - alpha) + 127) / 255) as u8
}

/// The samples of the screen, at the size of the image.
fn flatten(image: DynamicImage, samples: usize) -> Option<Pixmap> {
    let (width, height) = (image.width(), image.height());
    let len = samples * width as usize * height as usize;
    let data = match image {
        DynamicImage::ImageLuma8(gray) if samples == 1 => gray.into_raw(),
        DynamicImage::ImageRgb8(rgb) if samples == 3 => rgb.into_raw(),
        image => {
            let mut data = Vec::new();
            data.try_reserve_exact(len).ok()?;
            let mut push = |[r, g, b]: [u8; 3], a: u8| {
                if samples == 1 {
                    data.push(on_white(gray(r, g, b), a));
                } else {
                    data.extend([r, g, b].map(|v| on_white(v, a)));
                }
            };
            match image {
                DynamicImage::ImageRgb8(rgb) => rgb.pixels().for_each(|p| push(p.0, 255)),
                DynamicImage::ImageLuma8(l) => l.pixels().for_each(|p| push([p.0[0]; 3], 255)),
                image if image.color().has_color() => image
                    .into_rgba8()
                    .pixels()
                    .for_each(|p| push([p.0[0], p.0[1], p.0[2]], p.0[3])),
                image => image
                    .into_luma_alpha8()
                    .pixels()
                    .for_each(|p| push([p.0[0]; 3], p.0[1])),
            }
            data
        }
    };
    (data.len() == len).then_some(Pixmap {
        width,
        height,
        samples,
        data,
    })
}

/// Averages blocks of pixels to shrink, interpolates between them otherwise.
fn resize(pixmap: Pixmap, width: u32, height: u32) -> Option<Pixmap> {
    let (from_width, from_height, samples) = (pixmap.width, pixmap.height, pixmap.samples);
    if (from_width, from_height) == (width, height) {
        return Some(pixmap);
    }
    if width > from_width || height > from_height {
        return Some(pixmap.stretched(width, height));
    }
    let data = if samples == 1 {
        let image =
            ImageBuffer::<image::Luma<u8>, _>::from_raw(from_width, from_height, pixmap.data)?;
        imageops::thumbnail(&image, width, height).into_raw()
    } else {
        let image =
            ImageBuffer::<image::Rgb<u8>, _>::from_raw(from_width, from_height, pixmap.data)?;
        imageops::thumbnail(&image, width, height).into_raw()
    };
    Some(Pixmap {
        width,
        height,
        samples,
        data,
    })
}

fn render_raster(
    picture: &Picture,
    format: ImageFormat,
    orientation: Orientation,
    width: u32,
    height: u32,
    samples: usize,
) -> Option<Pixmap> {
    let unreadable = |e: image::ImageError| {
        eprintln!("Can't decode image {}: {:#}.", picture.path, e);
    };
    let decoder = reader(&picture.data, format)
        .into_decoder()
        .map_err(unreadable)
        .ok()?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        return None;
    }
    let image = DynamicImage::from_decoder(decoder)
        .map_err(unreadable)
        .ok()?;
    // Resized before being turned, so the sides swap when it turns by a quarter.
    let (w, h) = if swaps_sides(orientation) {
        (height, width)
    } else {
        (width, height)
    };
    let pixmap = resize(flatten(image, samples)?, w, h)?;
    if orientation == Orientation::NoTransforms {
        return Some(pixmap);
    }
    let mut image = if samples == 1 {
        DynamicImage::ImageLuma8(ImageBuffer::from_raw(w, h, pixmap.data)?)
    } else {
        DynamicImage::ImageRgb8(ImageBuffer::from_raw(w, h, pixmap.data)?)
    };
    image.apply_orientation(orientation);
    flatten(image, samples)
}

static SVG_FONTS: LazyLock<usvg::FontdbResolver> =
    LazyLock::new(|| usvg::FontdbResolver::new(svg_fonts));

/// The fonts shipped with the application and the user's, then the fallback ones.
fn svg_fonts() -> usvg::fontdb::Database {
    let mut db = usvg::fontdb::Database::new();
    for entry in walkdir::WalkDir::new(FONTS_DIRNAME)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
    {
        if let Ok(data) = std::fs::read(entry.path()) {
            db.load_font_data(data);
        }
    }
    for data in crate::font::FALLBACK_FONTS {
        db.load_font_source(usvg::fontdb::Source::Binary(Arc::new(data)));
    }
    db.set_serif_family("Noto Serif");
    db.set_sans_serif_family("Noto Sans");
    db.set_monospace_family("Source Code Variable");
    db.set_cursive_family("Parisienne");
    db
}

/// Sizes in points: one unit of an SVG is one point, as MuPDF has it.
fn svg_options() -> usvg::Options {
    usvg::Options {
        dpi: 72.0,
        font_family: "Noto Serif".to_string(),
        // MuPDF's page, for an SVG that gives no size.
        default_size: usvg::Size::from_wh(612.0, 792.0).expect("a positive size"),
        ..Default::default()
    }
}

/// What MuPDF takes for the size of an SVG whose root leaves it to the page: a US letter page.
/// Where `usvg` would follow the `viewBox`, the image would be laid out at another size. Also
/// whether there is a `viewBox`.
fn page_size(data: &[u8]) -> Option<((f32, f32), bool)> {
    const PAGE: (f32, f32) = (612.0, 792.0);
    let document = xml(data)?;
    let root = document.root_element();
    let (width, height) = (root.attribute("width"), root.attribute("height"));
    let relative = |v: Option<&str>| v.is_none_or(|v| v.trim_end().ends_with('%'));
    if !(relative(width) || relative(height))
        || (width.is_none() && height.is_none() && root.attribute("viewBox").is_some())
    {
        return None;
    }
    let side = |value: Option<&str>, page: f32| {
        let Some(value) = value.map(str::trim) else {
            return Some(page);
        };
        let digits = value.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
        let unit = match &value[digits.len()..] {
            "%" => page / 100.0,
            "pc" => 12.0,
            "mm" => 72.0 / 25.4,
            "cm" => 72.0 / 2.54,
            "in" => 72.0,
            "em" => 12.0,
            "ex" => 6.0,
            _ => 1.0,
        };
        let points = digits.parse::<f32>().ok()? * unit;
        (points > 0.0).then_some(points)
    };
    let size = (side(width, PAGE.0)?, side(height, PAGE.1)?);
    Some((size, root.attribute("viewBox").is_some()))
}

/// The path in the book of what `href` names in the SVG at `path`.
fn linked_path(path: &str, href: &str) -> String {
    let href = percent_decode_str(href.split('#').next().unwrap_or_default()).decode_utf8_lossy();
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    for part in href.split('/') {
        match part {
            "." | "" => (),
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// A raster image for resvg to draw, if it is small enough to be decoded.
fn image_kind(data: Arc<Vec<u8>>) -> Option<usvg::ImageKind> {
    let format = image::guess_format(&data).ok()?;
    let (width, height) = reader(&data, format).into_dimensions().ok()?;
    if u64::from(width) * u64::from(height) > MAX_RENDERED_PIXELS {
        return None;
    }
    match format {
        ImageFormat::Jpeg => Some(usvg::ImageKind::JPEG(data)),
        ImageFormat::Png => Some(usvg::ImageKind::PNG(data)),
        ImageFormat::Gif => Some(usvg::ImageKind::GIF(data)),
        ImageFormat::WebP => Some(usvg::ImageKind::WEBP(data)),
        _ => None,
    }
}

/// The prefixes SVG editors leave in a file without declaring them.
const NAMESPACES: [(&str, &str); 3] = [
    ("xlink", "http://www.w3.org/1999/xlink"),
    (
        "sodipodi",
        "http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd",
    ),
    ("inkscape", "http://www.inkscape.org/namespaces/inkscape"),
];

/// The text in UTF-8, the only encoding `usvg` reads. What is neither UTF-8 nor UTF-16 is taken
/// for windows-1252, of which ISO-8859-1 is a part.
fn utf8(data: Vec<u8>) -> Vec<u8> {
    let (skip, big) = match data.get(..2) {
        Some([0xfe, 0xff]) => (2, Some(true)),
        Some([0xff, 0xfe]) => (2, Some(false)),
        Some([0, b'<']) => (0, Some(true)),
        Some([b'<', 0]) => (0, Some(false)),
        _ => (0, None),
    };
    if let Some(big) = big {
        let units = data[skip..].chunks_exact(2).map(|pair| {
            let pair = [pair[0], pair[1]];
            if big {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            }
        });
        return char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect::<String>()
            .into_bytes();
    }
    // Where windows-1252 differs from the first 256 characters of Unicode, from 0x80.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    String::from_utf8(data).map_or_else(
        |e| {
            e.as_bytes()
                .iter()
                .map(|&b| match b {
                    0x80..=0x9f => HIGH[usize::from(b - 0x80)],
                    b => char::from(b),
                })
                .collect::<String>()
                .into_bytes()
        },
        String::into_bytes,
    )
}

fn xml(data: &[u8]) -> Option<usvg::roxmltree::Document<'_>> {
    let options = usvg::roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let text = std::str::from_utf8(data).ok()?;
    usvg::roxmltree::Document::parse_with_options(text, options).ok()
}

/// An SVG as `usvg` takes it. MuPDF's parser drew through faults that a strict one refuses: the
/// frequent ones are repaired.
fn readable_svg(data: Vec<u8>) -> Vec<u8> {
    let data = utf8(data);
    if xml(&data).is_some() {
        return data;
    }
    let mut text = String::from_utf8_lossy(&data)
        .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .replace("&nbsp;", "&#160;");
    if let Some(end) = text.rfind("</svg>") {
        text.truncate(end + "</svg>".len());
    }
    for (prefix, uri) in NAMESPACES {
        if text.contains(&format!("{prefix}:")) && !text.contains(&format!("xmlns:{prefix}=")) {
            if let Some(at) = text.find("<svg") {
                text.insert_str(at + "<svg".len(), &format!(r#" xmlns:{prefix}="{uri}""#));
            }
        }
    }
    text.into_bytes()
}

/// Parses an SVG, asking `link` for what it links to: never the file system.
fn parse_svg(
    path: &str,
    data: &[u8],
    font: &dyn usvg::FontResolver,
    link: impl Fn(&str) -> Option<Arc<Vec<u8>>> + Send + Sync,
) -> Option<usvg::Tree> {
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, data, _, _| image_kind(data)),
            resolve_string: Box::new(|href, _, _| image_kind(link(href)?)),
        },
        font,
    };
    usvg::Tree::from_data(data, &svg_options(), &resolvers)
        .map_err(|e| eprintln!("Can't read SVG {}: {:#}.", path, e))
        .ok()
}

fn open_svg(
    path: &str,
    data: Vec<u8>,
    fetch: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Option<Picture> {
    let data = readable_svg(data);
    let hrefs = Mutex::new(Vec::new());
    let tree = parse_svg(path, &data, usvg::Resolvers::default().font, |href| {
        hrefs.lock().ok()?.push(href.to_string());
        None
    })?;
    let (dims, unscaled) = match page_size(&data) {
        Some((dims, view_box)) => (dims, !view_box),
        None => ((tree.size().width(), tree.size().height()), false),
    };
    let mut linked = HashMap::new();
    for href in hrefs.into_inner().ok()? {
        if let Some(data) = fetch(&linked_path(path, &href)) {
            linked.insert(href, Arc::new(data));
        }
    }
    Some(Picture {
        path: path.to_string(),
        data,
        kind: Kind::Svg { linked, unscaled },
        dims,
    })
}

fn render_svg(
    picture: &Picture,
    linked: &HashMap<String, Arc<Vec<u8>>>,
    size: Option<(f32, f32)>,
    scale: f32,
    width: u32,
    height: u32,
    samples: usize,
) -> Option<Pixmap> {
    let tree = parse_svg(&picture.path, &picture.data, &*SVG_FONTS, |href| {
        linked.get(href).cloned()
    })?;
    let mut canvas = tiny_skia::Pixmap::new(width, height)?;
    canvas.fill(tiny_skia::Color::WHITE);
    // Centered and whole in its size, which is the drawing's own but for `page_size`.
    let transform = match size {
        Some((width, height)) => {
            let (w, h) = (tree.size().width(), tree.size().height());
            let fit = (width / w).min(height / h);
            tiny_skia::Transform::from_row(
                fit * scale,
                0.0,
                0.0,
                fit * scale,
                (width - w * fit) / 2.0 * scale,
                (height - h * fit) / 2.0 * scale,
            )
        }
        None => tiny_skia::Transform::from_scale(scale, scale),
    };
    resvg::render(&tree, transform, &mut canvas.as_mut());
    // Opaque, so the premultiplied samples are the colors themselves.
    let rgba = ImageBuffer::from_raw(width, height, canvas.take())?;
    flatten(DynamicImage::ImageRgba8(rgba), samples)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::jpeg::{JpegEncoder, PixelDensity};
    use image::{Rgb, RgbImage, RgbaImage};

    fn open(data: Vec<u8>) -> Option<Picture> {
        Picture::open("i", data, &mut |_| None)
    }

    /// Red on the left half, white on the right one.
    fn halves(width: u32, height: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, _| {
            Rgb(if x < width / 2 {
                [255, 0, 0]
            } else {
                [255, 255, 255]
            })
        }))
    }

    fn encode(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut data = Cursor::new(Vec::new());
        image.write_to(&mut data, format).unwrap();
        data.into_inner()
    }

    fn jpeg(width: u32, height: u32, dpi: Option<u16>) -> Vec<u8> {
        let mut data = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut data, 100);
        if let Some(dpi) = dpi {
            encoder.set_pixel_density(PixelDensity::dpi(dpi));
        }
        halves(width, height).write_with_encoder(encoder).unwrap();
        data
    }

    fn png_at(pixels_per_meter: (u32, u32)) -> Vec<u8> {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, 400, 200);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: pixels_per_meter.0,
            yppu: pixels_per_meter.1,
            unit: png::Unit::Meter,
        }));
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[128; 400 * 200])
            .unwrap();
        data
    }

    /// `jpeg` with an EXIF block: the orientation, and the resolution in dots per inch.
    fn with_exif(jpeg: Vec<u8>, orientation: u16, dpi: u32) -> Vec<u8> {
        let mut tiff = b"MM\0*\0\0\0\x08\0\x04".to_vec();
        for (tag, kind, value) in [
            (0x112u16, 3u16, u32::from(orientation) << 16),
            (0x11a, 5, 62),
            (0x11b, 5, 62),
            (0x128, 3, 2 << 16),
        ] {
            tiff.extend(tag.to_be_bytes());
            tiff.extend(kind.to_be_bytes());
            tiff.extend(1u32.to_be_bytes());
            tiff.extend(value.to_be_bytes());
        }
        tiff.extend([0; 4]);
        assert_eq!(tiff.len(), 62);
        tiff.extend(dpi.to_be_bytes());
        tiff.extend(1u32.to_be_bytes());
        let mut data = jpeg[..2].to_vec();
        data.extend([0xff, 0xe1]);
        data.extend((tiff.len() as u16 + 8).to_be_bytes());
        data.extend(b"Exif\0\0");
        data.extend(tiff);
        data.extend(&jpeg[2..]);
        data
    }

    fn sample(pixmap: &Pixmap, x: u32, y: u32) -> u8 {
        pixmap.data[(y * pixmap.width + x) as usize * pixmap.samples]
    }

    // The expected sizes and tones below are what MuPDF 1.27.0 gave for the same files.

    #[test]
    fn a_size_follows_the_resolution_written_in_the_file() {
        let dims = |data| open(data).unwrap().dims();
        assert_eq!(dims(jpeg(400, 200, None)), (300.0, 150.0));
        assert_eq!(dims(jpeg(400, 200, Some(300))), (96.0, 48.0));
        // Under 72 dots per inch counts as 72.
        assert_eq!(dims(jpeg(400, 200, Some(50))), (400.0, 200.0));
        assert_eq!(
            dims(with_exif(jpeg(400, 200, Some(300)), 1, 150)),
            (192.0, 96.0)
        );
        assert_eq!(
            dims(encode(&halves(400, 200), ImageFormat::Png)),
            (300.0, 150.0)
        );
        // Only the horizontal resolution of a PNG counts.
        assert_eq!(dims(png_at((11811, 3937))), (96.0, 48.0));
        assert_eq!(
            dims(encode(&halves(400, 200), ImageFormat::Gif)),
            (300.0, 150.0)
        );
    }

    #[test]
    fn a_jpeg_is_turned_as_its_exif_orientation_says() {
        let picture = open(with_exif(jpeg(80, 40, None), 6, 72)).unwrap();
        assert_eq!(picture.dims(), (40.0, 80.0));
        let pixmap = picture.render(1.0, 1).unwrap();
        assert_eq!((pixmap.width, pixmap.height), (40, 80));
        // The red left half comes on top.
        assert!(sample(&pixmap, 20, 10).abs_diff(130) <= 2);
        assert!(sample(&pixmap, 20, 70) >= 253);
    }

    #[test]
    fn every_format_renders_gray_and_color_at_any_scale() {
        for format in [
            ImageFormat::Jpeg,
            ImageFormat::Png,
            ImageFormat::Gif,
            ImageFormat::WebP,
        ] {
            let picture = open(encode(&halves(80, 40), format)).unwrap();
            assert_eq!(picture.dims(), (60.0, 30.0), "{format:?}");
            for scale in [0.5, 80.0 / 60.0, 3.0] {
                let gray = picture.render(scale, 1).unwrap();
                let side = |points: f32| (points * scale - 0.001).ceil() as u32;
                assert_eq!((gray.width, gray.height), (side(60.0), side(30.0)));
                assert_eq!(gray.data.len(), (gray.width * gray.height) as usize);
                // MuPDF's gray of pure red, far from a weighted sum of the samples (54).
                assert!(sample(&gray, 2, 2).abs_diff(130) <= 4, "{format:?}");
                assert!(sample(&gray, gray.width - 3, 2) >= 251, "{format:?}");
                let color = picture.render(scale, 3).unwrap();
                assert_eq!(color.data.len(), 3 * gray.data.len());
                assert!(color.data[0] >= 250 && color.data[1] <= 8, "{format:?}");
            }
        }
    }

    #[test]
    fn fit_keeps_the_proportions() {
        let picture = open(encode(&halves(80, 40), ImageFormat::Png)).unwrap();
        let pixmap = picture.fit(100.0, 100.0, 1).unwrap();
        assert_eq!((pixmap.width, pixmap.height), (100, 50));
    }

    #[test]
    fn transparency_shows_white_and_16_bits_are_read() {
        let clear = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, image::Rgba([0; 4])));
        for samples in [1, 3] {
            let pixmap = open(encode(&clear, ImageFormat::Png))
                .unwrap()
                .render(1.0, samples)
                .unwrap();
            assert!(pixmap.data.iter().all(|&v| v == 255));
        }
        let deep = DynamicImage::ImageLuma16(ImageBuffer::from_pixel(8, 8, image::Luma([0x8080])));
        let pixmap = open(encode(&deep, ImageFormat::Png))
            .unwrap()
            .render(1.0, 1)
            .unwrap();
        assert!(pixmap.data.iter().all(|&v| v == 128));
    }

    #[test]
    fn a_damaged_or_huge_image_gives_nothing() {
        assert!(open(Vec::new()).is_none());
        assert!(open(b"not an image".to_vec()).is_none());
        for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
            let data = encode(&halves(80, 40), format);
            for len in [4, 16, data.len() / 3, data.len() / 2] {
                if let Some(picture) = open(data[..len].to_vec()) {
                    // A JPEG cut short still shows what it holds.
                    picture.render(1.0, 1);
                }
            }
        }
        // A header announcing 60000 × 60000 pixels, without them.
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, 60_000, 60_000);
        encoder.set_color(png::ColorType::Grayscale);
        drop(encoder.write_header().unwrap());
        if let Some(picture) = open(data) {
            assert!(picture.render(0.01, 1).is_none());
        }
        // A size on the screen past any memory.
        let small = open(encode(&halves(80, 40), ImageFormat::Png)).unwrap();
        assert!(small.render(1000.0, 1).is_none());
        assert!(small.render(0.0, 1).is_none());
        assert!(small.render(f32::NAN, 1).is_none());
    }

    fn svg(attributes: &str, body: &str) -> Vec<u8> {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" {attributes}>{body}</svg>"#
        )
        .into_bytes()
    }

    #[test]
    fn an_svg_unit_is_a_point_and_a_relative_size_is_one_of_the_page() {
        for (attributes, dims) in [
            (r#"viewBox="0 0 150 120""#, (150.0, 120.0)),
            (r#"width="150px" height="120""#, (150.0, 120.0)),
            (r#"width="2in" height="1in""#, (144.0, 72.0)),
            (r#"width="12pc" height="10em""#, (144.0, 120.0)),
            (
                r#"width="100%" height="100%" viewBox="0 0 150 120""#,
                (612.0, 792.0),
            ),
            (r#"width="50%""#, (306.0, 792.0)),
            ("", (612.0, 792.0)),
        ] {
            let picture = open(svg(attributes, "")).unwrap();
            assert_eq!(picture.dims(), dims, "{attributes}");
        }
        for broken in ["", "<svg", "<html/>"] {
            assert!(open(broken.as_bytes().to_vec()).is_none(), "{broken:?}");
        }
    }

    #[test]
    fn a_deeply_nested_svg_does_not_crash() {
        let body = "<g>".repeat(100_000) + &"</g>".repeat(100_000);
        if let Some(picture) = open(svg(r#"width="10" height="10""#, &body)) {
            picture.render(1.0, 1);
        }
    }

    #[test]
    fn an_svg_cover_shows_the_image_of_the_book_it_links_to() {
        let cover = svg(
            r#"width="100%" height="100%" viewBox="0 0 80 40" preserveAspectRatio="xMidYMid meet""#,
            r#"<image width="80" height="40" xlink:href="../img%20s/c.png"/>"#,
        );
        let mut asked = Vec::new();
        let picture = Picture::open("OPS/text/cover.svg", cover.clone(), &mut |path| {
            asked.push(path.to_string());
            Some(encode(&halves(80, 40), ImageFormat::Png))
        })
        .unwrap();
        assert_eq!(asked, ["OPS/img s/c.png"]);
        // 612 × 792 points with the 2:1 drawing centered.
        let pixmap = picture.render(0.5, 1).unwrap();
        assert_eq!((pixmap.width, pixmap.height), (306, 396));
        assert!(sample(&pixmap, 50, 198).abs_diff(130) <= 3);
        assert_eq!(sample(&pixmap, 250, 198), 255);
        assert_eq!(sample(&pixmap, 50, 20), 255);
        // Without the file, and never from the file system.
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../icons/home.svg");
        let link = format!(
            r#"<image width="80" height="40" href="{}"/>"#,
            file.display()
        );
        let lone = open(svg(r#"width="80" height="40""#, &link)).unwrap();
        assert!(lone.render(1.0, 1).unwrap().data.iter().all(|&v| v == 255));
    }

    #[test]
    fn an_svg_draws_its_text() {
        let text = svg(
            r#"width="200" height="60""#,
            r#"<text x="10" y="40" font-family="nowhere" font-size="30">Title ♜</text>"#,
        );
        let pixmap = open(text).unwrap().render(1.0, 1).unwrap();
        assert!(pixmap.data.iter().filter(|&&v| v < 128).count() > 100);
    }

    /// `jpeg` with a Photoshop block of its own, holding these resources.
    fn with_photoshop(jpeg: Vec<u8>, resources: &[(u16, &str, &[u8])]) -> Vec<u8> {
        let mut segment = b"Photoshop 3.0\0".to_vec();
        for &(id, name, content) in resources {
            segment.extend(b"8BIM");
            segment.extend(id.to_be_bytes());
            segment.push(name.len() as u8);
            segment.extend(name.as_bytes());
            if name.len() % 2 == 0 {
                segment.push(0);
            }
            segment.extend((content.len() as u32).to_be_bytes());
            segment.extend(content);
            if content.len() % 2 == 1 {
                segment.push(0);
            }
        }
        let mut data = jpeg[..2].to_vec();
        data.extend([0xff, 0xed]);
        data.extend((segment.len() as u16 + 2).to_be_bytes());
        data.extend(segment);
        data.extend(&jpeg[2..]);
        data
    }

    #[test]
    fn a_photoshop_resolution_is_read_as_mupdf_read_it() {
        // 300 × 200 dots per inch.
        let found: &[u8] = &[1, 44, 0, 0, 0, 1, 0, 1, 0, 200, 0, 0, 0, 1, 0, 1];
        let dims = |resources: &[(u16, &str, &[u8])]| {
            open(with_photoshop(jpeg(400, 300, None), resources))
                .unwrap()
                .dims()
        };
        let read = (96.0, 108.0);
        let ignored = (300.0, 225.0);
        assert_eq!(dims(&[(0x3ed, "", found)]), read);
        assert_eq!(dims(&[(0x404, "", b"odd"), (0x3ed, "", found)]), read);
        // A named block leads the search astray.
        assert_eq!(
            dims(&[(0x404, "abc", b"data"), (0x3ed, "", found)]),
            ignored
        );
        assert_eq!(dims(&[(0x3ed, "abc", found)]), ignored);
        // Only a block of 16 bytes, in a segment of 42 at least.
        assert_eq!(dims(&[(0x3ed, "", &found[..12])]), ignored);
        assert_eq!(dims(&[(0x3ed, "", &[found, &[0; 2]].concat())]), ignored);
    }

    #[test]
    fn an_svg_in_another_encoding_is_read() {
        let text = |declaration: &str| {
            format!(
                r#"{declaration}<svg xmlns="http://www.w3.org/2000/svg" width="200" height="60"><text x="10" y="40" font-size="30">Été “œ” 5 €</text></svg>"#
            )
        };
        let draw = |data: Vec<u8>| open(data).map(|p| p.render(1.0, 1).unwrap().data);
        let expected = draw(text("").into_bytes()).unwrap();
        let windows_1252 = text(r#"<?xml version="1.0" encoding="windows-1252"?>"#)
            .chars()
            .map(|c| match c {
                '“' => 0x93,
                '”' => 0x94,
                'œ' => 0x9c,
                '€' => 0x80,
                c => u8::try_from(c).unwrap(),
            })
            .collect();
        assert_eq!(draw(windows_1252).as_ref(), Some(&expected), "windows-1252");
        let latin_1 = text(r#"<?xml version="1.0" encoding="ISO-8859-1"?>"#)
            .replace(['“', '”', 'œ', '€'], "")
            .chars()
            .map(|c| u8::try_from(c).unwrap())
            .collect();
        assert!(draw(latin_1).is_some(), "ISO-8859-1");
        let utf_16: Vec<u16> = text(r#"<?xml version="1.0" encoding="UTF-16"?>"#)
            .encode_utf16()
            .collect();
        for big in [false, true] {
            for bom in [false, true] {
                let data = bom
                    .then_some(0xfeff)
                    .into_iter()
                    .chain(utf_16.iter().copied())
                    .flat_map(|u| {
                        if big {
                            u.to_be_bytes()
                        } else {
                            u.to_le_bytes()
                        }
                    })
                    .collect();
                assert_eq!(draw(data).as_ref(), Some(&expected), "{big} {bom}");
            }
        }
    }

    #[test]
    fn an_svg_with_a_common_fault_is_drawn() {
        const ROOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10""#;
        const BLACK: &str = r#"<rect width="20" height="10"/>"#;
        for faulty in [
            format!(r##"{ROOT}>{BLACK}<use xlink:href="#a"/></svg>"##),
            format!(r#"{ROOT} sodipodi:docname="a" inkscape:version="1">{BLACK}</svg>"#),
            format!(r#"{ROOT}>{BLACK}<text>a&nbsp;b</text></svg>"#),
            format!("\n\n<?xml version=\"1.0\"?>\n{ROOT}>{BLACK}</svg>"),
            format!("{ROOT}>{BLACK}</svg>\n<script/>junk"),
        ] {
            let picture = open(faulty.clone().into_bytes()).expect(&faulty);
            assert_eq!(picture.dims(), (20.0, 10.0), "{faulty}");
            assert_eq!(picture.render(1.0, 1).unwrap().data[0], 0, "{faulty}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_shown_is_named() {
        const CHILD: &str = "PICTURE_ERRORS";
        if std::env::var_os(CHILD).is_some() {
            Picture::open("OPS/bad.svg", b"<svg".to_vec(), &mut |_| None);
            let png = encode(&halves(80, 40), ImageFormat::Png);
            Picture::open("OPS/cut.png", png[..png.len() / 2].to_vec(), &mut |_| None)
                .unwrap()
                .render(1.0, 1);
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "picture::tests::a_file_that_cannot_be_shown_is_named",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(errors.contains("Can't read SVG OPS/bad.svg: "), "{errors}");
        assert!(
            errors.contains("Can't decode image OPS/cut.png: "),
            "{errors}"
        );
    }

    #[test]
    fn every_icon_renders() {
        let icons = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../icons");
        for entry in std::fs::read_dir(icons).unwrap() {
            let path = entry.unwrap().path();
            let picture = Picture::from_file(&path).unwrap();
            let pixmap = picture.fit(64.0, 64.0, 1).unwrap();
            assert!(pixmap.data.iter().any(|&v| v < 200), "{}", path.display());
        }
    }
}
