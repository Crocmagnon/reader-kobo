pub mod djvu;
pub mod pdf;
pub mod epub;
pub mod html;

mod djvulibre_sys;
mod mupdf_sys;

use std::env;
use std::process::Command;
use std::path::Path;
use std::fs::{self, File};
use std::ffi::OsStr;
use std::collections::BTreeSet;
use std::os::unix::fs::FileExt;
use anyhow::{Error, format_err};
use regex::Regex;
use nix::sys::statvfs;
#[cfg(target_os = "linux")]
use nix::sys::sysinfo;
use fxhash::FxHashMap;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;
use serde::{Serialize, Deserialize};
use self::djvu::DjvuOpener;
use self::pdf::PdfOpener;
use self::epub::EpubDocument;
use self::html::HtmlDocument;
use crate::geom::{Boundary, CycleDir, Point};
use crate::metadata::{TextAlign, Annotation};
use crate::framebuffer::Pixmap;
use crate::settings::INTERNAL_CARD_ROOT;
use crate::device::CURRENT_DEVICE;

pub const BYTES_PER_PAGE: f64 = 2048.0;

/// What `relayout_position` comes back to for as long as the reader stays on `page`.
#[derive(Debug, Clone, Copy)]
pub struct RelayoutAnchor {
    location: usize,
    // The layout `location` was read in: it gives a page number its meaning.
    pages_count: usize,
    page: usize,
}

/// `page`, of a layout of `count` pages, in one of `new_count` pages. For documents whose
/// locations are page numbers. A `count` that doesn't hold `page` says nothing: only bounded.
pub fn scaled_page(page: usize, count: usize, new_count: usize) -> usize {
    // The first page stays first, even when it becomes several.
    let scaled = if 0 < page && page < count && count != new_count {
        // Where the middle of the page falls.
        (2 * page + 1) * new_count / (2 * count)
    } else {
        page
    };
    scaled.min(new_count.saturating_sub(1))
}

/// Position to show after a relayout of a reflowable document, given the
/// location `current` of the page displayed and the `pages_count` of its layout.
///
/// Resolving an offset gives the start of the page containing it, which can
/// precede the offset. Feeding that result into the next relayout would drift
/// backwards at each rotation, so the location the reader first had is kept as
/// an anchor for as long as the reader stays on the page it produced. Returns
/// the new position and the anchor to pass to the next call.
pub fn relayout_position(doc: &mut dyn Document, current: usize, pages_count: usize,
                         anchor: Option<RelayoutAnchor>) -> (usize, Option<RelayoutAnchor>) {
    let anchor = match anchor {
        Some(anchor) if anchor.page == current => anchor,
        _ => RelayoutAnchor { location: current, pages_count, page: current },
    };
    let new_count = doc.pages_count();
    let target = if doc.has_synthetic_page_numbers() {
        anchor.location.min(new_count.saturating_sub(1))
    } else {
        scaled_page(anchor.location, anchor.pages_count, new_count)
    };
    let new = doc.resolve_location(Location::Exact(target)).unwrap_or(current);
    (new, Some(RelayoutAnchor { page: new, ..anchor }))
}

/// Position to record for the page at offset `current`: `saved`, the one found on opening or
/// received since, if it falls on that page.
///
/// A position received from another device can point within a page, and must not be replaced
/// by that page's start: it would then be sent back as a page turned here.
/// It can also come before that start: the first page of a spine document holds everything from
/// the document's beginning.
pub fn kept_position(doc: &mut dyn Document, saved: usize, current: usize) -> usize {
    // Resolving a position in another file would lay that file out, which can take seconds.
    let on_the_page = |doc: &mut dyn Document| {
        doc.same_file(saved, current) && doc.resolve_location(Location::Exact(saved)) == Some(current)
    };
    if saved == current || on_the_page(doc) {
        saved
    } else {
        current
    }
}

#[derive(Debug, Clone, Serialize)]
pub enum Location {
    Exact(usize),
    Previous(usize),
    Next(usize),
    LocalUri(usize, String),
    Uri(String),
}

#[derive(Debug, Clone)]
pub struct BoundedText {
    pub text: String,
    pub rect: Boundary,
    pub location: TextLocation,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TextLocation {
    Static(usize, usize),
    Dynamic(usize),
}

impl TextLocation {
    pub fn location(self) -> usize {
        match self {
            TextLocation::Static(page, _) => page,
            TextLocation::Dynamic(offset) => offset,
        }
    }

    #[inline]
    pub fn min_max(self, other: Self) -> (Self, Self) {
        if self < other {
            (self, other)
        } else {
            (other, self)
        }
    }
}

#[derive(Debug, Clone)]
pub struct TocEntry {
    pub title: String,
    pub location: Location,
    pub index: usize,
    pub children: Vec<TocEntry>,
}

/// A footnote to show in a window: its HTML, and the archive path of its first image, if it has one.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct FootnoteContent {
    pub html: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Neighbors {
    pub has_previous_page: bool,
    pub has_next_page: bool,
}

pub trait Document: Send+Sync {
    /// Only background layout workers set this; ordinary reading stays uncancellable.
    fn set_layout_cancel_token(&mut self, _token: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>) {}
    fn dims(&self, index: usize) -> Option<(f32, f32)>;
    fn pages_count(&self) -> usize;

    fn toc(&mut self) -> Option<Vec<TocEntry>>;
    /// Stable source position for a TOC label. Never paginate a link target.
    fn toc_offset(&mut self, location: &Location) -> Option<usize> {
        match location {
            Location::Exact(offset) => Some(*offset),
            _ => None,
        }
    }
    fn chapter<'a>(&mut self, offset: usize, toc: &'a [TocEntry]) -> Option<(&'a TocEntry, f32, f32)>;
    /// Exact additional turns, allowing at most max_extra_files uncached continuation or boundary layouts.
    fn chapter_turns(&mut self, _offset: usize, _toc: &[TocEntry], _max_extra_files: usize) -> Option<usize> { None }
    /// Rendered spine and page, both zero-based. Never paginate for the footer.
    fn rendered_position(&self, _offset: usize) -> Option<(usize, usize)> { None }
    fn cached_page_index(&mut self, _toc: &[TocEntry]) -> Option<epub::PageIndex> { None }
    /// Cheap conservative predictor; may read source metadata, never paginates.
    fn pending_layout_bytes(&mut self, _loc: Location, _toc: &[TocEntry], _max_extra_files: usize) -> usize { 0 }

    /// Whether the two offsets are in the same file of the document, each file being laid out
    /// on its own. Never lays out.
    fn same_file(&self, _a: usize, _b: usize) -> bool { true }
    fn chapter_relative<'a>(&mut self, offset: usize, dir: CycleDir, toc: &'a [TocEntry]) -> Option<&'a TocEntry>;
    fn words(&mut self, loc: Location) -> Option<(Vec<BoundedText>, usize)>;
    fn lines(&mut self, loc: Location) -> Option<(Vec<BoundedText>, usize)>;
    fn links(&mut self, loc: Location) -> Option<(Vec<BoundedText>, usize)>;
    /// The HTML of the note that `uri`, a link found on the page at `offset`, points to, if it is one.
    fn note_html(&mut self, _offset: usize, _uri: &str) -> Option<FootnoteContent> { None }
    /// The bytes of the file at `path` in the document's archive.
    fn fetch_image(&mut self, _path: &str) -> Option<Vec<u8>> { None }
    fn images(&mut self, loc: Location) -> Option<(Vec<Boundary>, usize)>;
    /// The path and bytes of the image drawn under `point`, in the coordinates of the page at `loc`.
    fn image_at(&mut self, _loc: Location, _point: Point) -> Option<(String, Vec<u8>)> {
        None
    }

    fn pixmap(&mut self, loc: Location, scale: f32, samples: usize) -> Option<(Pixmap, usize)>;
    fn set_layout_cache_root(&mut self, _root: &Path) {}
    fn record_layout_use(&mut self, _opening: bool) {}
    fn flush_layout_cache(&mut self) {}
    /// Speculative navigation may decline work that would delay foreground use.
    fn prefetch_neighbor(&mut self, loc: Location) -> Option<usize> { self.resolve_location(loc) }
    /// Navigation controls need existence, without forcing adjacent page layout.
    fn has_neighbor(&mut self, loc: Location) -> bool { self.resolve_location(loc).is_some() }
    fn layout(&mut self, width: u32, height: u32, font_size: f32, dpi: u16);
    fn set_font_family(&mut self, family_name: &str, search_path: &str);
    fn set_font_weight(&mut self, _weight: f32) {}
    fn set_margin_width(&mut self, width: i32, with_progress_bar: bool);
    fn set_text_align(&mut self, text_align: TextAlign);
    fn set_line_height(&mut self, line_height: f32);
    fn set_hyphen_penalty(&mut self, hyphen_penalty: i32);
    fn set_stretch_tolerance(&mut self, stretch_tolerance: f32);
    fn set_ignore_document_css(&mut self, ignore: bool);
    fn set_extra_css(&mut self, _text: &str) {
    }
    fn get_node_data_at(&mut self, _offset: usize, _chunk_size: usize) -> Option<(String, String, String, String)> {
        None
    }

    fn title(&self) -> Option<String>;
    fn author(&self) -> Option<String>;
    fn metadata(&self, key: &str) -> Option<String>;

    fn is_reflowable(&self) -> bool;

    fn has_synthetic_page_numbers(&self) -> bool {
        false
    }

    fn save(&self, _path: &str) -> Result<(), Error> {
        Err(format_err!("this document can't be saved"))
    }

    /// The unscaled size of what `preview_pixmap` draws.
    fn preview_dims(&mut self) -> Option<(f32, f32)> {
        self.dims(0)
    }

    fn preview_pixmap(&mut self, width: f32, height: f32, samples: usize) -> Option<Pixmap> {
        self.dims(0).and_then(|dims| {
            let scale = (width / dims.0).min(height / dims.1);
            self.pixmap(Location::Exact(0), scale, samples)
        }).map(|(pixmap, _)| pixmap)
    }

    fn resolve_location(&mut self, loc: Location) -> Option<usize> {
        if self.pages_count() == 0 {
            return None;
        }

        match loc {
            Location::Exact(index) => {
                if index >= self.pages_count() {
                    None
                } else {
                    Some(index)
                }
            },
            Location::Previous(index) => {
                if index > 0 {
                    Some(index - 1)
                } else {
                    None
                }
            },
            Location::Next(index) => {
                if index < self.pages_count() - 1 {
                    Some(index + 1)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

pub fn file_kind<P: AsRef<Path>>(path: P) -> Option<String> {
    path.as_ref().extension()
        .and_then(OsStr::to_str)
        .map(str::to_lowercase)
        .or_else(|| guess_kind(path.as_ref())
                              .ok()
                              .map(String::from))
}

pub fn guess_kind<P: AsRef<Path>>(path: P) -> Result<&'static str, Error> {
    let file = File::open(path.as_ref())?;
    let mut magic = [0; 4];
    file.read_exact_at(&mut magic, 0)?;

    if &magic == b"PK\x03\x04" {
        let mut mime_type = [0; 28];
        file.read_exact_at(&mut mime_type, 30)?;
        if &mime_type == b"mimetypeapplication/epub+zip" {
            return Ok("epub");
        }
    } else if &magic == b"%PDF" {
        return Ok("pdf");
    } else if &magic == b"AT&T" {
        return Ok("djvu");
    }

    Err(format_err!("Unknown file type"))
}

pub trait HumanSize {
    fn human_size(&self) -> String;
}

const SIZE_BASE: f32 = 1024.0;

impl HumanSize for u64 {
    fn human_size(&self) -> String {
        let value = *self as f32;
        let level = (value.max(1.0).log(SIZE_BASE).floor() as usize).min(3);
        let factor = value / (SIZE_BASE).powi(level as i32);
        let precision = level.saturating_sub(1 + factor.log(10.0).floor() as usize);
        format!("{0:.1$} {2}", factor, precision, ['B', 'K', 'M', 'G'][level])
    }
}

pub fn asciify(name: &str) -> String {
    name.nfkd().filter(|&c| !is_combining_mark(c)).collect::<String>()
        .replace('œ', "oe")
        .replace('Œ', "Oe")
        .replace('æ', "ae")
        .replace('Æ', "Ae")
        .replace(['—', '–'], "-")
        .replace('’', "'")
}

pub fn open<P: AsRef<Path>>(path: P) -> Option<Box<dyn Document>> {
    file_kind(path.as_ref()).and_then(|k| {
        match k.as_ref() {
            "epub" => {
                EpubDocument::new(&path)
                             .map_err(|e| eprintln!("{}: {:#}.", path.as_ref().display(), e))
                             .map(|d| Box::new(d) as Box<dyn Document>).ok()
            },
            "html" | "htm" => {
                HtmlDocument::new(&path)
                             .map_err(|e| eprintln!("{}: {:#}.", path.as_ref().display(), e))
                             .map(|d| Box::new(d) as Box<dyn Document>).ok()
            },
            "djvu" | "djv" => {
                DjvuOpener::new().and_then(|o| {
                    o.open(path)
                     .map(|d| Box::new(d) as Box<dyn Document>)
                })
            },
            _ => {
                PdfOpener::new().and_then(|mut o| {
                    if matches!(k.as_ref(), "mobi" | "fb2" | "xps" | "txt") {
                        o.load_user_stylesheet();
                    }
                    o.open(path)
                     .map(|d| Box::new(d) as Box<dyn Document>)
                })
            },
        }
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SimpleTocEntry {
    Leaf(String, TocLocation),
    Container(String, TocLocation, Vec<SimpleTocEntry>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TocLocation {
    Exact(usize),
    Uri(String),
}

impl From<TocLocation> for Location {
    fn from(loc: TocLocation) -> Location {
        match loc {
            TocLocation::Exact(n) => Location::Exact(n),
            TocLocation::Uri(uri) => Location::Uri(uri),
        }
    }
}

pub fn toc_as_html(toc: &[TocEntry], chap_index: usize) -> String {
    let mut buf = format!(
        "<html>\n\t<head>\n\t\t<title>Table of Contents</title>\n\t\t\
        <link rel=\"stylesheet\" type=\"text/css\" href=\"{}\"/>\n\t\
        </head>\n\t<body>\n",
        if Path::new("css/toc-user.css").exists() {"css/toc-user.css"} else {"css/toc.css"});
    toc_as_html_aux(toc, chap_index, 0, &mut buf);
    buf.push_str("\t</body>\n</html>");
    buf
}

pub fn toc_as_html_aux(toc: &[TocEntry], chap_index: usize, depth: usize, buf: &mut String) {
    buf.push_str(&"\t".repeat(depth + 2));
    buf.push_str("<ul>\n");
    for entry in toc {
        buf.push_str(&"\t".repeat(depth + 3));
        match entry.location {
            Location::Exact(n) => buf.push_str(&format!("<li><a href=\"@{}\">", n)),
            Location::Uri(ref uri) => buf.push_str(&format!("<li><a href=\"@{}\">", uri)),
            _ => buf.push_str("<li><a href=\"#\">"),
        }
        let title = entry.title.replace('<', "&lt;").replace('>', "&gt;");
        if entry.index == chap_index {
            buf.push_str(&format!("<strong>{}</strong>", title));
        } else {
            buf.push_str(&title);
        }
        buf.push_str("</a></li>\n");
        if !entry.children.is_empty() {
            toc_as_html_aux(&entry.children, chap_index, depth + 1, buf);
        }
    }
    buf.push_str(&"\t".repeat(depth + 2));
    buf.push_str("</ul>\n");
}

pub fn annotations_as_html(annotations: &[Annotation], active_range: Option<(TextLocation, TextLocation)>) -> String {
    let mut buf = "<html>\n\t<head>\n\t\t<title>Annotations</title>\n\t\t\
                   <link rel=\"stylesheet\" type=\"text/css\" href=\"css/annotations.css\"/>\n\t\
                   </head>\n\t<body>\n".to_string();
    buf.push_str("\t\t<ul>\n");
    for annot in annotations {
        let mut note = annot.note.replace('<', "&lt;").replace('>', "&gt;");
        let mut text = annot.text.replace('<', "&lt;").replace('>', "&gt;");
        let start = annot.selection[0];
        if active_range.map_or(false, |(first, last)| start >= first && start <= last) {
            if !note.is_empty() {
                note = format!("<b>{}</b>", note);
            }
            text = format!("<b>{}</b>", text);
        }
        if note.is_empty() {
            buf.push_str(&format!("\t\t<li><a href=\"@{}\">{}</a></li>\n", start.location(), text));
        } else {
            buf.push_str(&format!("\t\t<li><a href=\"@{}\"><i>{}</i> — {}</a></li>\n", start.location(), note, text));
        }
    }
    buf.push_str("\t\t</ul>\n");
    buf.push_str("\t</body>\n</html>");
    buf
}

pub fn bookmarks_as_html(bookmarks: &BTreeSet<usize>, index: usize, synthetic: bool) -> String {
    let mut buf = "<html>\n\t<head>\n\t\t<title>Bookmarks</title>\n\t\t\
                   <link rel=\"stylesheet\" type=\"text/css\" href=\"css/bookmarks.css\"/>\n\t\
                   </head>\n\t<body>\n".to_string();
    buf.push_str("\t\t<ul>\n");
    for bkm in bookmarks {
        let mut text = if synthetic {
            format!("{:.1}", *bkm as f64 / BYTES_PER_PAGE)
        } else {
            format!("{}", bkm + 1)
        };
        if *bkm == index {
            text = format!("<b>{}</b>", text);
        }
        buf.push_str(&format!("\t\t<li><a href=\"@{}\">{}</a></li>\n", bkm, text));
    }
    buf.push_str("\t\t</ul>\n");
    buf.push_str("\t</body>\n</html>");
    buf
}

#[inline]
fn chapter(index: usize, pages_count: usize, toc: &[TocEntry]) -> Option<(&TocEntry, f32, f32)> {
    let mut chap = None;
    let mut chap_index = 0;
    let mut end_index = pages_count;
    chapter_aux(toc, index, &mut chap, &mut chap_index, &mut end_index);
    chap.and_then(|c| Some((c, (index - chap_index) as f32 / (end_index - chap_index) as f32, (end_index - index) as f32)))
}

fn chapter_aux<'a>(toc: &'a [TocEntry], index: usize, chap: &mut Option<&'a TocEntry>,
                   chap_index: &mut usize, end_index: &mut usize) {
    for entry in toc {
        if let Location::Exact(entry_index) = entry.location {
            if entry_index <= index && (chap.is_none() || entry_index > *chap_index) {
                *chap = Some(entry);
                *chap_index = entry_index;
            }
            if entry_index > index && entry_index < *end_index {
                *end_index = entry_index;
            }
        }
        chapter_aux(&entry.children, index, chap, chap_index, end_index);
    }
}

#[inline]
fn chapter_relative(index: usize, dir: CycleDir, toc: &[TocEntry]) -> Option<&TocEntry> {
    let chap = chapter(index, usize::MAX, toc).map(|(c, _, _)| c);

    match dir {
        CycleDir::Previous => previous_chapter(chap, index, toc),
        CycleDir::Next => next_chapter(chap, index, toc),
    }
}

fn previous_chapter<'a>(chap: Option<&TocEntry>, index: usize, toc: &'a [TocEntry]) -> Option<&'a TocEntry> {
    for entry in toc.iter().rev() {
        let result = previous_chapter(chap, index, &entry.children);
        if result.is_some() {
            return result;
        }

        if let Some(chap) = chap {
            if entry.index < chap.index {
                if let Location::Exact(entry_index) = entry.location {
                    if entry_index != index {
                        return Some(entry)
                    }
                }
            }
        } else {
            if let Location::Exact(entry_index) = entry.location {
                if entry_index < index {
                    return Some(entry);
                }
            }
        }
    }
    None
}

fn next_chapter<'a>(chap: Option<&TocEntry>, index: usize, toc: &'a [TocEntry]) -> Option<&'a TocEntry> {
    for entry in toc {
        if let Some(chap) = chap {
            if entry.index > chap.index {
                if let Location::Exact(entry_index) = entry.location {
                    if entry_index != index {
                        return Some(entry)
                    }
                }
            }
        } else {
            if let Location::Exact(entry_index) = entry.location {
                if entry_index > index {
                    return Some(entry);
                }
            }
        }

        let result = next_chapter(chap, index, &entry.children);
        if result.is_some() {
            return result;
        }
    }
    None
}

pub fn chapter_from_uri<'a>(target_uri: &str, toc: &'a [TocEntry]) -> Option<&'a TocEntry> {
    for entry in toc {
        if let Location::Uri(ref uri) = entry.location {
            if uri.starts_with(target_uri) {
                return Some(entry);
            }
        }
        let result = chapter_from_uri(target_uri, &entry.children);
        if result.is_some() {
            return result;
        }
    }
    None
}

const CPUINFO_KEYS: [&str; 3] = ["Processor", "Features", "Hardware"];
const HWINFO_KEYS: [&str; 19] = ["CPU", "PCB", "DisplayPanel", "DisplayCtrl", "DisplayBusWidth",
                                 "DisplayResolution", "FrontLight", "FrontLight_LEDrv", "FL_PWM",
                                 "TouchCtrl", "TouchType", "Battery", "IFlash", "RamSize", "RamType",
                                 "LightSensor", "HallSensor", "RSensor", "Wifi"];

pub fn sys_info_as_html() -> String {
    let mut buf = "<html>\n\t<head>\n\t\t<title>System Info</title>\n\t\t\
                   <link rel=\"stylesheet\" type=\"text/css\" \
                   href=\"css/sysinfo.css\"/>\n\t</head>\n\t<body>\n".to_string();

    buf.push_str("\t\t<table>\n");

    buf.push_str("\t\t\t<tr>\n");
    buf.push_str("\t\t\t\t<td class=\"key\">Model name</td>\n");
    buf.push_str(&format!("\t\t\t\t<td class=\"value\">{}</td>\n", CURRENT_DEVICE.model));
    buf.push_str("\t\t\t</tr>\n");

    buf.push_str("\t\t\t<tr>\n");
    buf.push_str("\t\t\t\t<td class=\"key\">Hardware</td>\n");
    buf.push_str(&format!("\t\t\t\t<td class=\"value\">Mark {}</td>\n", CURRENT_DEVICE.mark()));
    buf.push_str("\t\t\t</tr>\n");
    buf.push_str("\t\t\t<tr class=\"sep\"></tr>\n");

    for (name, var) in [("Code name", "PRODUCT"),
                         ("Model number", "MODEL_NUMBER"),
                         ("Firmware version", "FIRMWARE_VERSION")].iter() {
        if let Ok(value) = env::var(var) {
            buf.push_str("\t\t\t<tr>\n");
            buf.push_str(&format!("\t\t\t\t<td class=\"key\">{}</td>\n", name));
            buf.push_str(&format!("\t\t\t\t<td class=\"value\">{}</td>\n", value));
            buf.push_str("\t\t\t</tr>\n");
        }
    }

    buf.push_str("\t\t\t<tr class=\"sep\"></tr>\n");

    let output = Command::new("scripts/ip.sh")
                         .output()
                         .map_err(|e| eprintln!("Can't execute command: {:#}.", e))
                         .ok();

    if let Some(stdout) = output.filter(|output| output.status.success())
                                .and_then(|output| String::from_utf8(output.stdout).ok())
                                .filter(|stdout| !stdout.is_empty()) {
        buf.push_str("\t\t\t<tr>\n");
        buf.push_str("\t\t\t\t<td>IP Address</td>\n");
        buf.push_str(&format!("\t\t\t\t<td>{}</td>\n", stdout));
        buf.push_str("\t\t\t</tr>\n");
    }

    if let Ok(info) = statvfs::statvfs(INTERNAL_CARD_ROOT) {
        let fbs = info.fragment_size() as u64;
        let free = info.blocks_free() as u64 * fbs;
        let total = info.blocks() as u64 * fbs;
        buf.push_str("\t\t\t<tr>\n");
        buf.push_str("\t\t\t\t<td>Storage (Free / Total)</td>\n");
        buf.push_str(&format!("\t\t\t\t<td>{} / {}</td>\n", free.human_size(), total.human_size()));
        buf.push_str("\t\t\t</tr>\n");
    }

    #[cfg(target_os = "linux")]
    if let Ok(info) = sysinfo::sysinfo() {
        buf.push_str("\t\t\t<tr>\n");
        buf.push_str("\t\t\t\t<td>Memory (Free / Total)</td>\n");
        buf.push_str(&format!("\t\t\t\t<td>{} / {}</td>\n",
                              info.ram_unused().human_size(),
                              info.ram_total().human_size()));
        buf.push_str("\t\t\t</tr>\n");
        let load = info.load_average();
        buf.push_str("\t\t\t<tr>\n");
        buf.push_str("\t\t\t\t<td>Load Average</td>\n");
        buf.push_str(&format!("\t\t\t\t<td>{:.1}% {:.1}% {:.1}%</td>\n",
                              load.0 * 100.0,
                              load.1 * 100.0,
                              load.2 * 100.0));
        buf.push_str("\t\t\t</tr>\n");
    }

    buf.push_str("\t\t\t<tr class=\"sep\"></tr>\n");

    if let Ok(info) = fs::read_to_string("/proc/cpuinfo") {
        for line in info.lines() {
            if let Some(index) = line.find(':') {
                let key = line[0..index].trim();
                let value = line[index+1..].trim();
                if CPUINFO_KEYS.contains(&key) {
                    buf.push_str("\t\t\t<tr>\n");
                    buf.push_str(&format!("\t\t\t\t<td class=\"key\">{}</td>\n", key));
                    buf.push_str(&format!("\t\t\t\t<td class=\"value\">{}</td>\n", value));
                    buf.push_str("\t\t\t</tr>\n");
                }
            }
        }
    }

    buf.push_str("\t\t\t<tr class=\"sep\"></tr>\n");

    let output = Command::new("/bin/ntx_hwconfig")
                         .args(&["-s", "/dev/mmcblk0"])
                         .output()
                         .map_err(|e| eprintln!("Can't execute command: {:#}.", e))
                         .ok();

    let mut map = FxHashMap::default();

    if let Some(stdout) = output.and_then(|output| String::from_utf8(output.stdout).ok()) {
        let re = Regex::new(r#"\[\d+\]\s+(?P<key>[^=]+)='(?P<value>[^']+)'"#).unwrap();
        for caps in re.captures_iter(&stdout) {
            map.insert(caps["key"].to_string(), caps["value"].to_string());
        }
    }

    if !map.is_empty() {
        for key in HWINFO_KEYS.iter() {
            if let Some(value) = map.get(*key) {
                buf.push_str("\t\t\t<tr>\n");
                buf.push_str(&format!("\t\t\t\t<td>{}</td>\n", key));
                buf.push_str(&format!("\t\t\t\t<td>{}</td>\n", value));
                buf.push_str("\t\t\t</tr>\n");
            }
        }
    }

    buf.push_str("\t\t</table>\n\t</body>\n</html>");
    buf
}

#[cfg(test)]
mod page_number_tests {
    use std::fs;
    use super::*;
    use super::pdf::PdfOpener;
    use crate::reader_hub::test_support::TempDir;

    #[test]
    fn a_page_number_keeps_its_place_in_another_page_count() {
        assert_eq!(scaled_page(250, 467, 230), 123);
        assert_eq!(scaled_page(123, 230, 467), 250);
        assert_eq!(scaled_page(250, 467, 467), 250);
        assert_eq!(scaled_page(466, 467, 230), 229);
        assert_eq!(scaled_page(0, 467, 230), 0);
        assert_eq!(scaled_page(0, 230, 467), 0);
        // A count that was never set.
        assert_eq!(scaled_page(0, 1, 230), 0);
        assert_eq!(scaled_page(3, 1, 230), 3);
        assert_eq!(scaled_page(250, 1, 230), 229);
        assert_eq!(scaled_page(5, 10, 0), 0);
    }

    /// The numbers of the paragraphs starting on `page`.
    fn paragraphs(doc: &mut dyn Document, page: usize) -> Vec<usize> {
        let (words, _) = doc.words(Location::Exact(page)).unwrap();
        words.iter().filter_map(|w| w.text.strip_prefix('#')?.parse().ok()).collect()
    }

    #[test]
    fn a_relayout_of_a_fictionbook_stays_at_the_same_place() {
        let dir = TempDir::new("relayout-fb2");
        let path = dir.join("book.fb2");
        let body: String = (0..600)
            .map(|n| format!("<p>#{n} the quick brown fox jumps over the lazy dog on its way home.</p>"))
            .collect();
        fs::write(&path, format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\
                  <FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\">\
                  <body><section>{body}</section></body></FictionBook>")).unwrap();
        let mut doc = PdfOpener::new().unwrap().open(&path).unwrap();
        doc.layout(600, 800, 12.5, 300);
        let count = doc.pages_count();
        let start = count * 250 / 467;
        let first = paragraphs(&mut doc, start)[0];

        doc.layout(600, 800, 9.5, 300);
        let (page, _) = relayout_position(&mut doc, start, count, None);
        let last = (page + 1).min(doc.pages_count() - 1);
        let around: Vec<usize> = (page.saturating_sub(1) ..= last).flat_map(|p| paragraphs(&mut doc, p)).collect();
        assert!(around.contains(&first), "page {page}/{}: {around:?}, not {first}", doc.pages_count());

        let (mut current, mut current_count, mut anchor) = (start, count, None);
        for size in [13.0, 13.5, 14.0, 14.5, 15.0, 14.5, 14.0, 13.5, 13.0, 12.5] {
            doc.layout(600, 800, size, 300);
            (current, anchor) = relayout_position(&mut doc, current, current_count, anchor);
            current_count = doc.pages_count();
        }
        assert_eq!(current, start);
    }
}
