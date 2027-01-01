use crate::clock;
use crate::document::epub::EpubDocument;
use crate::document::html::HtmlDocument;
use crate::document::{Document, SimpleTocEntry, TextLocation};
use crate::helpers::datetime_format;
use crate::reader_hub::adapters::plato::is_ours;
use crate::search::{is_blank, Pattern};
use jiff::civil::DateTime;
use regex::Regex;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const DEFAULT_CONTRAST_EXPONENT: f32 = 1.0;
pub const DEFAULT_CONTRAST_GRAY: f32 = 224.0;

pub type Metadata = Vec<Info>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Info {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub subtitle: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// The site an article comes from.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub site: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub year: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub publisher: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub series: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub edition: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub volume: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub number: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub identifier: String,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub categories: BTreeSet<String>,
    pub file: FileInfo,
    #[serde(skip_serializing)]
    pub reader: Option<ReaderInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toc: Option<Vec<SimpleTocEntry>>,
    #[serde(with = "datetime_format")]
    pub added: DateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileInfo {
    pub path: PathBuf,
    pub kind: String,
    pub size: u64,
}

impl Default for FileInfo {
    fn default() -> Self {
        FileInfo {
            path: PathBuf::default(),
            kind: String::default(),
            size: u64::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Annotation {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    pub selection: [TextLocation; 2],
    #[serde(with = "datetime_format")]
    pub modified: DateTime,
}

impl Default for Annotation {
    fn default() -> Self {
        Annotation {
            note: String::new(),
            text: String::new(),
            selection: [TextLocation::Dynamic(0), TextLocation::Dynamic(1)],
            modified: clock::local_now(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum TextAlign {
    Justify,
    Left,
    Right,
    Center,
}

impl TextAlign {
    /// The name shown in the reader.
    pub fn label(self) -> &'static str {
        match self {
            TextAlign::Justify => "Justifié",
            TextAlign::Left => "À gauche",
            TextAlign::Right => "À droite",
            TextAlign::Center => "Centré",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReaderInfo {
    /// Marked new, kept for what was written in the book: to be read through `Info::reading`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// Opened but never read past its start: still new to the reader.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub at_start: bool,
    #[serde(with = "datetime_format")]
    pub opened: DateTime,
    pub current_page: usize,
    pub pages_count: usize,
    pub finished: bool,
    pub dithered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin_width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_progress_bar: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book_turns: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_align: Option<TextAlign>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contrast_exponent: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contrast_gray: Option<f32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub page_names: BTreeMap<usize, String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub bookmarks: BTreeSet<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
}

impl Default for ReaderInfo {
    fn default() -> Self {
        ReaderInfo {
            unread: false,
            at_start: false,
            opened: clock::local_now(),
            current_page: 0,
            pages_count: 1,
            finished: false,
            dithered: false,
            rotation: None,
            margin_width: None,
            show_progress_bar: None,
            book_turns: None,
            font_family: None,
            font_size: None,
            font_weight: None,
            text_align: None,
            line_height: None,
            contrast_exponent: None,
            contrast_gray: None,
            page_names: BTreeMap::new(),
            bookmarks: BTreeSet::new(),
            annotations: Vec::new(),
        }
    }
}

impl ReaderInfo {
    /// Adds the annotations, bookmarks and page names of `other` that are not here yet, and
    /// tells whether there were any. A page already named keeps its name.
    pub fn add_writings(&mut self, other: &ReaderInfo) -> bool {
        let count = |r: &ReaderInfo| r.annotations.len() + r.bookmarks.len() + r.page_names.len();
        let before = count(self);
        for a in &other.annotations {
            let known = |b: &Annotation| {
                (&b.selection, &b.text, &b.note) == (&a.selection, &a.text, &a.note)
            };
            if !self.annotations.iter().any(known) {
                self.annotations.push(a.clone());
            }
        }
        self.bookmarks.extend(&other.bookmarks);
        for (&page, name) in &other.page_names {
            self.page_names.entry(page).or_insert_with(|| name.clone());
        }
        count(self) > before
    }

    /// What is left once the book is marked new: nothing if nothing was written in it.
    pub fn marked_new(self) -> Option<ReaderInfo> {
        let written = !self.annotations.is_empty()
            || !self.bookmarks.is_empty()
            || !self.page_names.is_empty();
        written.then(|| ReaderInfo {
            unread: true,
            annotations: self.annotations,
            bookmarks: self.bookmarks,
            page_names: self.page_names,
            ..Default::default()
        })
    }
}

impl Default for Info {
    fn default() -> Self {
        Info {
            title: String::default(),
            subtitle: String::default(),
            author: String::default(),
            site: String::default(),
            year: String::default(),
            language: String::default(),
            publisher: String::default(),
            series: String::default(),
            edition: String::default(),
            volume: String::default(),
            number: String::default(),
            identifier: String::default(),
            categories: BTreeSet::new(),
            file: FileInfo::default(),
            added: clock::local_now(),
            reader: None,
            toc: None,
        }
    }
}

#[derive(Debug, Copy, Clone)]
pub enum Status {
    New,
    Reading(f32),
    Finished,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum SimpleStatus {
    New,
    Reading,
    Finished,
}

impl Info {
    /// The reading state the reader is shown: new until read past the start.
    fn read_past_start(&self) -> Option<&ReaderInfo> {
        self.reading().filter(|r| !r.at_start)
    }

    /// The reading in progress or done: `None` for a new book, even one holding annotations.
    pub fn reading(&self) -> Option<&ReaderInfo> {
        self.reader.as_ref().filter(|r| !r.unread)
    }

    pub fn status(&self) -> Status {
        if let Some(r) = self.read_past_start() {
            if r.finished {
                Status::Finished
            } else {
                Status::Reading(r.current_page as f32 / r.pages_count as f32)
            }
        } else {
            Status::New
        }
    }

    pub fn simple_status(&self) -> SimpleStatus {
        if let Some(r) = self.read_past_start() {
            if r.finished {
                SimpleStatus::Finished
            } else {
                SimpleStatus::Reading
            }
        } else {
            SimpleStatus::New
        }
    }

    pub fn file_stem(&self) -> String {
        self.file
            .path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    /// The title as shown, with a non-breaking space before the number: a title cut in two lines
    /// keeps it with the word before, a number alone being too short for a second line.
    pub fn title(&self) -> String {
        if self.title.is_empty() {
            return self.file_stem();
        }

        let mut title = self.title.clone();

        if !self.number.is_empty() && self.series.is_empty() {
            title = format!("{}\u{a0}#{}", title, self.number);
        }

        if !self.volume.is_empty() {
            title = format!("{} — vol. {}", title, self.volume);
        }

        if !self.subtitle.is_empty() {
            title = if self.subtitle.starts_with(char::is_alphanumeric)
                && title.ends_with(char::is_alphanumeric)
            {
                format!("{}: {}", title, self.subtitle)
            } else {
                format!("{} {}", title, self.subtitle)
            };
        }

        if !self.series.is_empty() && !self.number.is_empty() {
            title = format!("{} ({}\u{a0}#{})", title, self.series, self.number);
        }

        title
    }

    /// Who a book is listed under: an article's site, else the author.
    pub fn byline(&self) -> &str {
        if self.site.is_empty() {
            &self.author
        } else {
            &self.site
        }
    }

    // TODO: handle the following case: *Walter M. Miller Jr.*?
    // NOTE: e.g.: John Le Carré: the space between *Le* and *Carré*
    // is a non-breaking space
    pub fn alphabetic_author(&self) -> &str {
        let name = if self.author.is_empty() {
            &self.site
        } else {
            &self.author
        };
        name.split(',')
            .next()
            .and_then(|a| a.split(' ').next_back())
            .unwrap_or_default()
    }

    pub fn alphabetic_title(&self) -> &str {
        let mut start = 0;

        let lang = if self.language.is_empty() || self.language.starts_with("en") {
            "en"
        } else if self.language.starts_with("fr") {
            "fr"
        } else {
            &self.language
        };

        if let Some(m) = TITLE_PREFIXES.get(lang).and_then(|re| re.find(&self.title)) {
            start = m.end()
        }

        &self.title[start..]
    }
}

pub fn make_query(text: &str) -> Option<Regex> {
    if is_blank(text) {
        return None;
    }

    let text = text
        .replace('a', "[aáàâä]")
        .replace('e', "[eéèêë]")
        .replace('i', "[iíìîï]")
        .replace('o', "[oóòôö]")
        .replace('u', "[uúùûü]")
        .replace('c', "[cç]")
        .replace("ae", "(ae|æ)")
        .replace("oe", "(oe|œ)");
    Regex::new(&format!("(?i){}", text))
        .map_err(|e| eprintln!("Can't create query: {:#}.", e))
        .ok()
}

#[derive(Debug, Clone, Default)]
pub struct BookQuery {
    pub free: Option<Pattern>,
    pub title: Option<Pattern>,
    pub subtitle: Option<Pattern>,
    pub author: Option<Pattern>,
    pub year: Option<Pattern>,
    pub language: Option<Pattern>,
    pub publisher: Option<Pattern>,
    pub series: Option<Pattern>,
    pub edition: Option<Pattern>,
    pub volume: Option<Pattern>,
    pub number: Option<Pattern>,
    pub reading: Option<bool>,
    pub new: Option<bool>,
    pub finished: Option<bool>,
    pub annotations: Option<bool>,
    pub bookmarks: Option<bool>,
    pub opened_after: Option<(bool, DateTime)>,
    pub added_after: Option<(bool, DateTime)>,
}

impl BookQuery {
    pub fn new(text: &str) -> Option<BookQuery> {
        let mut buf = Vec::new();
        let mut query = BookQuery::default();
        for word in text.rsplit(' ') {
            let mut chars = word.chars().peekable();
            match chars.next() {
                Some('\'') => {
                    let mut invert = false;
                    if chars.peek() == Some(&'!') {
                        invert = true;
                        chars.next();
                    }
                    match chars.next() {
                        Some('t') => {
                            buf.reverse();
                            query.title = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('u') => {
                            buf.reverse();
                            query.subtitle = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('a') => {
                            buf.reverse();
                            query.author = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('y') => {
                            buf.reverse();
                            query.year = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('l') => {
                            buf.reverse();
                            query.language = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('p') => {
                            buf.reverse();
                            query.publisher = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('s') => {
                            buf.reverse();
                            query.series = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('e') => {
                            buf.reverse();
                            query.edition = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('v') => {
                            buf.reverse();
                            query.volume = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('n') => {
                            buf.reverse();
                            query.number = Pattern::new(&buf.join(" "));
                            buf.clear();
                        }
                        Some('R') => query.reading = Some(!invert),
                        Some('N') => query.new = Some(!invert),
                        Some('F') => query.finished = Some(!invert),
                        Some('A') => query.annotations = Some(!invert),
                        Some('B') => query.bookmarks = Some(!invert),
                        Some('O') => {
                            buf.reverse();
                            query.opened_after =
                                DateTime::strptime(datetime_format::FORMAT, &buf.join(" "))
                                    .ok()
                                    .map(|opened| (!invert, opened));
                            buf.clear();
                        }
                        Some('D') => {
                            buf.reverse();
                            query.added_after =
                                DateTime::strptime(datetime_format::FORMAT, &buf.join(" "))
                                    .ok()
                                    .map(|added| (!invert, added));
                            buf.clear();
                        }
                        Some('\'') => buf.push(&word[1..]),
                        _ => (),
                    }
                }
                _ => buf.push(word),
            }
        }
        buf.reverse();
        query.free = Pattern::new(&buf.join(" "));
        if query.free.is_none()
            && query.title.is_none()
            && query.subtitle.is_none()
            && query.author.is_none()
            && query.year.is_none()
            && query.language.is_none()
            && query.publisher.is_none()
            && query.series.is_none()
            && query.edition.is_none()
            && query.volume.is_none()
            && query.number.is_none()
            && query.reading.is_none()
            && query.new.is_none()
            && query.finished.is_none()
            && query.annotations.is_none()
            && query.bookmarks.is_none()
            && query.opened_after.is_none()
            && query.added_after.is_none()
        {
            None
        } else {
            Some(query)
        }
    }

    #[inline]
    pub fn is_match(&self, info: &Info) -> bool {
        self.free.as_ref().map(|p| {
            p.is_match(&info.title)
                || p.is_match(&info.subtitle)
                || p.is_match(&info.author)
                || p.is_match(&info.site)
                || p.is_match(&info.series)
                // The volume, as "saga 2" or as listed, "Saga #2".
                || (!info.series.is_empty()
                    && p.is_match(&format!("{} {}", info.series, info.number)))
                // A reader-hub file is named after ids, which match at random.
                || (!is_ours(info) && info.file.path.to_str().map_or(false, |s| p.is_match(s)))
        }) != Some(false)
            && self.title.as_ref().map(|p| p.is_match(&info.title)) != Some(false)
            && self.subtitle.as_ref().map(|p| p.is_match(&info.subtitle)) != Some(false)
            && self.author.as_ref().map(|p| p.is_match(&info.author)) != Some(false)
            && self.year.as_ref().map(|p| p.is_match(&info.year)) != Some(false)
            && self.language.as_ref().map(|p| p.is_match(&info.language)) != Some(false)
            && self.publisher.as_ref().map(|p| p.is_match(&info.publisher)) != Some(false)
            && self.series.as_ref().map(|p| p.is_match(&info.series)) != Some(false)
            && self.edition.as_ref().map(|p| p.is_match(&info.edition)) != Some(false)
            && self.volume.as_ref().map(|p| p.is_match(&info.volume)) != Some(false)
            && self.number.as_ref().map(|p| p.is_match(&info.number)) != Some(false)
            && self
                .reading
                .as_ref()
                .map(|eq| info.simple_status().eq(&SimpleStatus::Reading) == *eq)
                != Some(false)
            && self
                .new
                .as_ref()
                .map(|eq| info.simple_status().eq(&SimpleStatus::New) == *eq)
                != Some(false)
            && self
                .finished
                .as_ref()
                .map(|eq| info.simple_status().eq(&SimpleStatus::Finished) == *eq)
                != Some(false)
            && self.annotations.as_ref().map(|eq| {
                info.reader
                    .as_ref()
                    .map_or(false, |r| !r.annotations.is_empty())
                    == *eq
            }) != Some(false)
            && self.bookmarks.as_ref().map(|eq| {
                info.reader
                    .as_ref()
                    .map_or(false, |r| !r.bookmarks.is_empty())
                    == *eq
            }) != Some(false)
            && self
                .opened_after
                .as_ref()
                .map(|(eq, opened)| info.reading().map_or(false, |r| r.opened.gt(opened)) == *eq)
                != Some(false)
            && self
                .added_after
                .as_ref()
                .map(|(eq, added)| info.added.gt(added) == *eq)
                != Some(false)
    }
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum SortMethod {
    Opened,
    Added,
    Status,
    Progress,
    Title,
    Year,
    Author,
    Series,
    Pages,
    Size,
    Kind,
    FileName,
    FilePath,
    /// Keep the order given by the library (server rank).
    Rank,
}

impl SortMethod {
    pub fn reverse_order(self) -> bool {
        !matches!(
            self,
            SortMethod::Author
                | SortMethod::Title
                | SortMethod::Series
                | SortMethod::Kind
                | SortMethod::FileName
                | SortMethod::FilePath
                | SortMethod::Rank
        )
    }

    pub fn is_status_related(self) -> bool {
        matches!(
            self,
            SortMethod::Opened | SortMethod::Status | SortMethod::Progress
        )
    }

    pub fn label(&self) -> &str {
        match *self {
            SortMethod::Opened => "Date d'ouverture",
            SortMethod::Added => "Date d'ajout",
            SortMethod::Status => "État",
            SortMethod::Progress => "Progression",
            SortMethod::Author => "Auteur",
            SortMethod::Title => "Titre",
            SortMethod::Year => "Année",
            SortMethod::Series => "Série",
            SortMethod::Size => "Taille du fichier",
            SortMethod::Kind => "Type de fichier",
            SortMethod::Pages => "Nombre de pages",
            SortMethod::FileName => "Nom de fichier",
            SortMethod::FilePath => "Chemin du fichier",
            SortMethod::Rank => "Rang",
        }
    }

    pub fn title(self) -> String {
        format!("Tri : {}", self.label())
    }
}

pub fn sort(md: &mut Metadata, sort_method: SortMethod, reverse_order: bool) {
    let sort_fn = sorter(sort_method);

    if reverse_order {
        md.sort_by(|a, b| sort_fn(a, b).reverse());
    } else {
        md.sort_by(sort_fn);
    }
}

#[inline]
pub fn sorter(sort_method: SortMethod) -> fn(&Info, &Info) -> Ordering {
    match sort_method {
        SortMethod::Opened => sort_opened,
        SortMethod::Added => sort_added,
        SortMethod::Status => sort_status,
        SortMethod::Progress => sort_progress,
        SortMethod::Author => sort_author,
        SortMethod::Title => sort_title,
        SortMethod::Year => sort_year,
        SortMethod::Series => sort_series,
        SortMethod::Size => sort_size,
        SortMethod::Kind => sort_kind,
        SortMethod::Pages => sort_pages,
        SortMethod::FileName => sort_filename,
        SortMethod::FilePath => sort_filepath,
        SortMethod::Rank => |_, _| Ordering::Equal,
    }
}

pub fn sort_opened(i1: &Info, i2: &Info) -> Ordering {
    i1.reading()
        .map(|r1| r1.opened)
        .cmp(&i2.reading().map(|r2| r2.opened))
}

pub fn sort_added(i1: &Info, i2: &Info) -> Ordering {
    i1.added.cmp(&i2.added)
}

// luu

pub fn sort_added_opened(i1: &Info, i2: &Info) -> Ordering {
    Some(i1.added).cmp(&i2.reading().map(|r2| r2.opened))
}

pub fn sort_opened_added(i1: &Info, i2: &Info) -> Ordering {
    i1.reading().map(|r1| r1.opened).cmp(&Some(i2.added))
}

pub fn sort_pages(i1: &Info, i2: &Info) -> Ordering {
    i1.reading()
        .map(|r1| r1.pages_count)
        .cmp(&i2.reading().map(|r2| r2.pages_count))
}

// FIXME: 'Z'.cmp('É') equals Ordering::Less
pub fn sort_author(i1: &Info, i2: &Info) -> Ordering {
    i1.alphabetic_author().cmp(i2.alphabetic_author())
}

pub fn sort_title(i1: &Info, i2: &Info) -> Ordering {
    i1.alphabetic_title().cmp(i2.alphabetic_title())
}

pub fn sort_status(i1: &Info, i2: &Info) -> Ordering {
    match (i1.simple_status(), i2.simple_status()) {
        (SimpleStatus::Reading, SimpleStatus::Reading)
        | (SimpleStatus::Finished, SimpleStatus::Finished) => sort_opened(i1, i2),
        (SimpleStatus::New, SimpleStatus::New) => sort_added(i1, i2),
        (SimpleStatus::New, SimpleStatus::Finished) => Ordering::Greater,
        (SimpleStatus::Finished, SimpleStatus::New) => Ordering::Less,
        // luu make new greater
        // (SimpleStatus::New, SimpleStatus::Reading) => Ordering::Less,
        // (SimpleStatus::Reading, SimpleStatus::New) => Ordering::Greater,
        (SimpleStatus::New, SimpleStatus::Reading) => sort_added_opened(i1, i2),
        (SimpleStatus::Reading, SimpleStatus::New) => sort_opened_added(i1, i2),
        (SimpleStatus::Finished, SimpleStatus::Reading) => Ordering::Less,
        (SimpleStatus::Reading, SimpleStatus::Finished) => Ordering::Greater,
    }
}

// Ordering: Finished < New < Reading.
pub fn sort_progress(i1: &Info, i2: &Info) -> Ordering {
    match (i1.status(), i2.status()) {
        (Status::Finished, Status::Finished) => Ordering::Equal,
        (Status::New, Status::New) => Ordering::Equal,
        (Status::New, Status::Finished) => Ordering::Greater,
        (Status::Finished, Status::New) => Ordering::Less,
        (Status::New, Status::Reading(..)) => Ordering::Less,
        (Status::Reading(..), Status::New) => Ordering::Greater,
        (Status::Finished, Status::Reading(..)) => Ordering::Less,
        (Status::Reading(..), Status::Finished) => Ordering::Greater,
        (Status::Reading(p1), Status::Reading(p2)) => {
            p1.partial_cmp(&p2).unwrap_or(Ordering::Equal)
        }
    }
}

pub fn sort_size(i1: &Info, i2: &Info) -> Ordering {
    i1.file.size.cmp(&i2.file.size)
}

pub fn sort_kind(i1: &Info, i2: &Info) -> Ordering {
    i1.file.kind.cmp(&i2.file.kind)
}

pub fn sort_year(i1: &Info, i2: &Info) -> Ordering {
    i1.year.cmp(&i2.year)
}

pub fn sort_series(i1: &Info, i2: &Info) -> Ordering {
    i1.series.cmp(&i2.series).then_with(|| {
        usize::from_str_radix(&i1.number, 10)
            .ok()
            .zip(usize::from_str_radix(&i2.number, 10).ok())
            .map_or_else(|| i1.number.cmp(&i2.number), |(a, b)| a.cmp(&b))
    })
}

pub fn sort_filename(i1: &Info, i2: &Info) -> Ordering {
    i1.file.path.file_name().cmp(&i2.file.path.file_name())
}

pub fn sort_filepath(i1: &Info, i2: &Info) -> Ordering {
    i1.file.path.cmp(&i2.file.path)
}

pub static TITLE_PREFIXES: LazyLock<FxHashMap<&'static str, Regex>> = LazyLock::new(|| {
    let mut p = FxHashMap::default();
    p.insert("en", Regex::new(r"^(The|An?)\s").expect("a valid pattern"));
    p.insert(
        "fr",
        Regex::new(r"^(Les?\s|La\s|L’|Une?\s|Des?\s|Du\s)").expect("a valid pattern"),
    );
    p
});

#[inline]
pub fn extract_metadata_from_document(prefix: &Path, info: &mut Info) {
    let path = prefix.join(&info.file.path);

    match info.file.kind.as_ref() {
        "epub" => match EpubDocument::new(&path) {
            Ok(doc) => {
                info.title = doc.title().unwrap_or_default();
                info.author = doc.author().unwrap_or_default();
                info.year = doc.year().unwrap_or_default();
                info.publisher = doc.publisher().unwrap_or_default();
                if let Some((title, index)) = doc.series() {
                    info.series = title;
                    info.number = index;
                }
                info.language = doc.language().unwrap_or_default();
                info.categories.append(&mut doc.categories());
            }
            Err(e) => eprintln!("Can't open {}: {:#}.", info.file.path.display(), e),
        },
        "html" | "htm" => match HtmlDocument::new(&path) {
            Ok(doc) => {
                info.title = doc.title().unwrap_or_default();
                info.author = doc.author().unwrap_or_default();
                info.language = doc.language().unwrap_or_default();
            }
            Err(e) => eprintln!("Can't open {}: {:#}.", info.file.path.display(), e),
        },
        _ => {
            eprintln!(
                "Don't know how to extract metadata from {}.",
                info.file.kind
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_written_before_are_read_and_written_unchanged() {
        // Écrites par chrono : des dates sans fuseau, à la seconde. Les deux dernières heures
        // n'existent pas ou existent deux fois en France.
        for date in [
            "1970-01-01 00:00:00",
            "2026-08-02 09:05:07",
            "2026-03-29 02:30:00",
            "2026-10-25 02:30:00",
        ] {
            let info: Info = serde_json::from_value(serde_json::json!({"added": date})).unwrap();
            assert_eq!(serde_json::to_value(&info).unwrap()["added"], date);

            let reader: ReaderInfo = serde_json::from_value(serde_json::json!({
                "opened": date,
                "annotations": [{"selection": [0, 1], "modified": date}],
            }))
            .unwrap();
            let written = serde_json::to_value(&reader).unwrap();
            assert_eq!(written["opened"], date);
            assert_eq!(written["annotations"][0]["modified"], date);
        }
    }

    #[test]
    fn a_search_query_takes_dates() {
        let query = BookQuery::new("'O 2026-01-01 00:00:00 '!D 2026-08-02 09:05:07").unwrap();
        let date = |s| DateTime::strptime(datetime_format::FORMAT, s).unwrap();
        assert_eq!(
            query.opened_after,
            Some((true, date("2026-01-01 00:00:00")))
        );
        assert_eq!(
            query.added_after,
            Some((false, date("2026-08-02 09:05:07")))
        );
    }

    /// As a list written by hand could have it.
    #[test]
    fn a_book_whose_path_has_no_file_name_has_an_empty_title() {
        for path in ["", ".."] {
            let mut info = Info::default();
            info.file.path = PathBuf::from(path);
            assert_eq!(info.title(), "");
        }
    }
}
