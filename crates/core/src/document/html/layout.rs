use crate::color::Color;
use crate::color::BLACK;
use crate::font::{Font, FontFamily, RenderPlan};
use crate::geom::{Edge, Point, Rectangle};
use crate::helpers::primary_language;
pub use crate::metadata::TextAlign;
use hypher::Lang;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::LazyLock;

#[derive(Debug, Clone)]
pub struct RootData {
    pub start_offset: usize,
    pub spine_dir: PathBuf,
    pub rect: Rectangle,
}

#[derive(Debug, Clone)]
pub struct DrawState {
    pub position: Point,
    pub floats: FxHashMap<usize, Vec<Rectangle>>,
    pub prefix: Option<String>,
    pub min_column_widths: Vec<i32>,
    pub max_column_widths: Vec<i32>,
    pub column_widths: Vec<i32>,
    pub center_table: bool,
}

impl Default for DrawState {
    fn default() -> Self {
        DrawState {
            position: Point::default(),
            floats: FxHashMap::default(),
            prefix: None,
            min_column_widths: Vec::new(),
            max_column_widths: Vec::new(),
            column_widths: Vec::new(),
            center_table: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StyleData {
    pub display: Display,
    pub visibility: Visibility,
    pub float: Option<Float>,
    pub width: i32,
    pub height: i32,
    pub min_width: i32,
    pub max_width: Option<i32>,
    pub min_height: i32,
    pub max_height: Option<i32>,
    pub margin: Edge,
    pub auto_margins: [bool; 2],
    pub margin_top_strut: MarginStrut,
    pub margin_bottom_strut: MarginStrut,
    pub padding: Edge,
    pub background: Option<Color>,
    pub borders: [Border; 4],
    pub relative_offset: Point,
    pub start_x: i32,
    pub end_x: i32,
    pub retain_whitespace: bool,
    pub text_align: TextAlign,
    pub text_indent: i32,
    pub text_indent_ratio: Option<f32>,
    pub line_height: i32,
    pub line_height_ratio: Option<f32>,
    pub root_font_size: f32,
    pub definite_height: Option<i32>,
    pub language: Option<String>,
    pub font_kind: FontKind,
    pub font_style: FontStyle,
    pub font_weight: FontWeight,
    pub font_size: f32,
    pub font_features: Option<Vec<String>>,
    pub color: Color,
    /// Not inherited as in CSS: the lines of the ancestors, which the element cannot remove.
    pub decorations: Decorations,
    pub letter_spacing: i32,
    pub word_spacing: WordSpacing,
    pub vertical_align: i32,
    pub list_style_type: Option<ListStyleType>,
    pub uri: Option<String>,
}

#[derive(Debug, Copy, Clone, Default)]
pub struct Decorations {
    pub underline: Option<Decorator>,
    pub line_through: Option<Decorator>,
}

/// The element that draws a line: its font, size, colour and baseline place it under all of
/// its text, whatever the children's.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct Decorator {
    pub offset: usize,
    pub font_kind: FontKind,
    pub font_style: FontStyle,
    pub font_weight: FontWeight,
    pub font_size: u32,
    pub vertical_align: i32,
    pub color: Color,
}

#[derive(Debug, Copy, Clone, Default)]
pub struct Border {
    pub width: i32,
    // 0 = solid, 1 = dotted, 2 = dashed.
    pub pattern: u8,
    pub color: Option<Color>,
}

#[derive(Debug, Copy, Clone)]
pub enum WordSpacing {
    Normal,
    Length(i32),
    Ratio(f32),
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Float {
    Left,
    Right,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Display {
    Block,
    Inline,
    InlineTable,
    None,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Visibility {
    Visible,
    Hidden,
    Collapse,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum ListStyleType {
    Disc,
    Circle,
    Square,
    Decimal,
    LowerRoman,
    UpperRoman,
    LowerAlpha,
    UpperAlpha,
    LowerGreek,
    UpperGreek,
    None,
}

#[derive(Debug, Clone)]
pub struct ChildArtifact {
    // Cell decoration is deferred until the row height is known.
    pub cell_style: Option<StyleData>,
    pub sibling_style: SiblingStyle,
    pub rects: Vec<Option<Rectangle>>,
}

#[derive(Debug, Clone)]
pub struct SiblingStyle {
    pub bottom_margin: MarginStrut,
    pub padding: Edge,
    pub margin: Edge,
}

#[derive(Debug, Clone)]
pub struct LineStats {
    pub width: i32,
    pub merged_width: i32,
    pub glues_count: usize,
    pub started: bool,
}

impl Default for LineStats {
    fn default() -> Self {
        LineStats {
            width: 0,
            merged_width: 0,
            glues_count: 0,
            started: false,
        }
    }
}

impl Default for SiblingStyle {
    fn default() -> Self {
        SiblingStyle {
            bottom_margin: MarginStrut::default(),
            padding: Edge::default(),
            margin: Edge::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoopContext {
    pub index: usize,
    pub sibling_style: SiblingStyle,
    pub is_first: bool,
    pub is_last: bool,
}

impl Default for LoopContext {
    fn default() -> Self {
        LoopContext {
            index: 0,
            sibling_style: SiblingStyle::default(),
            is_first: false,
            is_last: false,
        }
    }
}

impl Default for StyleData {
    fn default() -> Self {
        StyleData {
            display: Display::Block,
            visibility: Visibility::Visible,
            float: None,
            width: 0,
            height: 0,
            min_width: 0,
            max_width: None,
            min_height: 0,
            max_height: None,
            margin: Edge::default(),
            auto_margins: [false; 2],
            margin_top_strut: MarginStrut::default(),
            margin_bottom_strut: MarginStrut::default(),
            padding: Edge::default(),
            background: None,
            borders: [Border::default(); 4],
            relative_offset: Point::default(),
            start_x: 0,
            end_x: 0,
            retain_whitespace: false,
            text_align: TextAlign::Left,
            text_indent: 0,
            text_indent_ratio: None,
            line_height: 0,
            line_height_ratio: None,
            root_font_size: 0.0,
            definite_height: None,
            language: None,
            font_kind: FontKind::Serif,
            font_style: FontStyle::Normal,
            font_weight: FontWeight::Normal,
            font_size: 0.0,
            font_features: None,
            color: BLACK,
            decorations: Decorations::default(),
            letter_spacing: 0,
            word_spacing: WordSpacing::Normal,
            vertical_align: 0,
            list_style_type: None,
            uri: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum InlineMaterial {
    Text(TextMaterial),
    Image(ImageMaterial),
    Float(FloatMaterial),
    Glue(GlueMaterial),
    Penalty(PenaltyMaterial),
    Box(i32),
    LineBreak,
}

impl InlineMaterial {
    pub fn offset(&self) -> Option<usize> {
        match self {
            InlineMaterial::Text(TextMaterial { offset, .. })
            | InlineMaterial::Image(ImageMaterial { offset, .. })
            | InlineMaterial::Float(FloatMaterial { offset, .. }) => Some(*offset),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            InlineMaterial::Text(TextMaterial { ref text, .. }) => Some(text),
            _ => None,
        }
    }

    /// An image that sits on the line like a word: a space beside it is a break opportunity.
    pub fn is_inline_image(&self) -> bool {
        matches!(self, InlineMaterial::Image(ImageMaterial { style, .. })
                 if style.display != Display::Block && style.float.is_none())
    }
}

#[derive(Debug, Clone)]
pub struct TextMaterial {
    pub offset: usize,
    pub text: String,
    pub style: StyleData,
}

#[derive(Debug, Clone)]
pub struct ImageMaterial {
    pub offset: usize,
    pub path: String,
    pub style: StyleData,
}

#[derive(Debug, Clone)]
pub struct FloatMaterial {
    pub offset: usize,
    pub inlines: Vec<InlineMaterial>,
    pub style: StyleData,
}

#[derive(Debug, Clone)]
pub struct FloatElement {
    pub width: i32,
    pub height: i32,
    pub margin: Edge,
    pub side: Float,
    pub commands: Vec<DrawCommand>,
}

#[derive(Debug, Clone)]
pub struct GlueMaterial {
    pub width: i32,
    pub stretch: i32,
    pub shrink: i32,
}

#[derive(Debug, Clone)]
pub struct PenaltyMaterial {
    pub width: i32,
    pub penalty: i32,
    pub flagged: bool,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum FontKind {
    Serif,
    SansSerif,
    Monospace,
    Cursive,
    Fantasy,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum FontStyle {
    Normal,
    Italic,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum FontWeight {
    Normal,
    Bold,
}

pub struct Fonts {
    pub serif: FontFamily,
    pub sans_serif: FontFamily,
    pub monospace: FontFamily,
    pub cursive: Font,
    pub fantasy: Font,
}

impl Fonts {
    pub fn get_mut(
        &mut self,
        font_kind: FontKind,
        font_style: FontStyle,
        font_weight: FontWeight,
    ) -> &mut Font {
        match font_kind {
            FontKind::Serif => match (font_style, font_weight) {
                (FontStyle::Normal, FontWeight::Normal) => &mut self.serif.regular,
                (FontStyle::Normal, FontWeight::Bold) => &mut self.serif.bold,
                (FontStyle::Italic, FontWeight::Normal) => &mut self.serif.italic,
                (FontStyle::Italic, FontWeight::Bold) => &mut self.serif.bold_italic,
            },
            FontKind::SansSerif => match (font_style, font_weight) {
                (FontStyle::Normal, FontWeight::Normal) => &mut self.sans_serif.regular,
                (FontStyle::Normal, FontWeight::Bold) => &mut self.sans_serif.bold,
                (FontStyle::Italic, FontWeight::Normal) => &mut self.sans_serif.italic,
                (FontStyle::Italic, FontWeight::Bold) => &mut self.sans_serif.bold_italic,
            },
            FontKind::Monospace => match (font_style, font_weight) {
                (FontStyle::Normal, FontWeight::Normal) => &mut self.monospace.regular,
                (FontStyle::Normal, FontWeight::Bold) => &mut self.monospace.bold,
                (FontStyle::Italic, FontWeight::Normal) => &mut self.monospace.italic,
                (FontStyle::Italic, FontWeight::Bold) => &mut self.monospace.bold_italic,
            },
            FontKind::Cursive => &mut self.cursive,
            FontKind::Fantasy => &mut self.fantasy,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ParagraphElement {
    Text(TextElement),
    Image(ImageElement),
    Nothing,
}

#[derive(Debug, Clone)]
pub struct TextElement {
    pub offset: usize,
    pub language: Option<String>,
    pub text: String,
    pub plan: RenderPlan,
    pub font_features: Option<Vec<String>>,
    pub font_kind: FontKind,
    pub font_style: FontStyle,
    pub font_weight: FontWeight,
    pub font_size: u32,
    pub ascender: i32,
    pub descender: i32,
    pub letter_spacing: i32,
    pub vertical_align: i32,
    pub color: Color,
    pub decorations: Decorations,
    pub background: Option<Color>,
    pub float: Option<Float>, // handle float for text
    pub margin: Edge,
    pub uri: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ImageElement {
    pub offset: usize,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    pub vertical_align: i32,
    pub relative_offset: Point,
    pub display: Display,
    pub margin: Edge,
    pub path: String,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DrawCommand {
    Text(TextCommand),
    ExtraText(TextCommand),
    Image(ImageCommand),
    Background(BackgroundCommand),
    Marker(usize),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundCommand {
    pub offset: usize,
    pub position: Point,
    pub rect: Rectangle,
    pub color: Color,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextCommand {
    pub offset: usize,
    pub position: Point,
    pub text: String,
    pub plan: RenderPlan,
    pub font_kind: FontKind,
    pub font_style: FontStyle,
    pub font_weight: FontWeight,
    pub font_size: u32,
    pub color: Color,
    pub uri: Option<String>,
    pub rect: Rectangle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageCommand {
    pub offset: usize,
    pub position: Point,
    pub scale: f32,
    pub path: String,
    pub uri: Option<String>,
    pub rect: Rectangle,
}

impl DrawCommand {
    pub fn offset(&self) -> usize {
        match *self {
            DrawCommand::Text(TextCommand { offset, .. }) => offset,
            DrawCommand::ExtraText(TextCommand { offset, .. }) => offset,
            DrawCommand::Image(ImageCommand { offset, .. }) => offset,
            DrawCommand::Background(BackgroundCommand { offset, .. }) => offset,
            DrawCommand::Marker(offset) => offset,
        }
    }

    pub fn rect(&self) -> Option<Rectangle> {
        match *self {
            DrawCommand::Text(TextCommand { rect, .. }) => Some(rect),
            DrawCommand::ExtraText(TextCommand { rect, .. }) => Some(rect),
            DrawCommand::Image(ImageCommand { rect, .. }) => Some(rect),
            DrawCommand::Background(BackgroundCommand { rect, .. }) => Some(rect),
            _ => None,
        }
    }

    pub fn position_mut(&mut self) -> Option<&mut Point> {
        match *self {
            DrawCommand::Text(TextCommand {
                ref mut position, ..
            }) => Some(position),
            DrawCommand::ExtraText(TextCommand {
                ref mut position, ..
            }) => Some(position),
            DrawCommand::Image(ImageCommand {
                ref mut position, ..
            }) => Some(position),
            DrawCommand::Background(BackgroundCommand {
                ref mut position, ..
            }) => Some(position),
            _ => None,
        }
    }

    pub fn translate(&mut self, delta: Point) {
        if let Some(position) = self.position_mut() {
            *position += delta;
        }
        let rect = match self {
            DrawCommand::Text(command) | DrawCommand::ExtraText(command) => &mut command.rect,
            DrawCommand::Image(command) => &mut command.rect,
            DrawCommand::Background(command) => &mut command.rect,
            DrawCommand::Marker(..) => return,
        };
        rect.min += delta;
        rect.max += delta;
    }

    pub fn add_offset(&mut self, delta: usize) {
        let offset = match self {
            DrawCommand::Text(command) | DrawCommand::ExtraText(command) => &mut command.offset,
            DrawCommand::Image(command) => &mut command.offset,
            DrawCommand::Background(command) => &mut command.offset,
            DrawCommand::Marker(offset) => offset,
        };
        *offset += delta;
    }
}

// Keep both extrema until the whole adjoining-margin group is resolved.
// Adding a negative margin must not lose the positive part for the next sibling.
#[derive(Debug, Copy, Clone, Default)]
pub struct MarginStrut {
    positive: i32,
    negative: i32,
}

impl MarginStrut {
    pub fn new(value: i32) -> Self {
        Self {
            positive: value.max(0),
            negative: value.min(0),
        }
    }
    pub fn merge(&mut self, other: Self) {
        self.positive = self.positive.max(other.positive);
        self.negative = self.negative.min(other.negative);
    }
    pub fn value(self) -> i32 {
        self.positive + self.negative
    }
}

pub fn collapse_margins(a: i32, b: i32) -> i32 {
    if a >= 0 && b >= 0 {
        a.max(b)
    } else if a < 0 && b < 0 {
        a.min(b)
    } else {
        a + b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hyph_lang() {
        for (tag, lang) in [
            ("EN", Lang::English),
            ("en-GB", Lang::English),
            ("en-US", Lang::English),
            ("fr-CA", Lang::French),
            ("fra", Lang::French),
            ("fre-FR", Lang::French),
            ("French", Lang::French),
            ("eng", Lang::English),
            ("en_US", Lang::English),
            ("DE-ZZZ", Lang::German),
            ("de-CH-uuu", Lang::German),
            ("la-x-classic", Lang::Latin),
            ("sr-Cyrl", Lang::Serbian),
            ("el-monoton", Lang::Greek),
        ] {
            assert_eq!(hyph_lang(tag), Some(lang), "{tag}");
        }
        for tag in [
            "",
            "y",
            "ro",
            "el",
            "el-polyton",
            "sr",
            "no",
            "zh-latn-pinyin",
        ] {
            assert_eq!(hyph_lang(tag), None, "{tag}");
        }
    }

    #[test]
    fn hyphenation_bounds_are_those_of_the_tex_patterns() {
        for (bounds, tags) in [
            ((1, 1), "as bn gu hi kn ml mr or pa ta te el-monoton"),
            ((1, 2), "af ka"),
            ((1, 3), "sa"),
            ((2, 2), "be bg ca da de es fi gl hr hu is it kmr la lt"),
            ((2, 2), "mn-cyrl nb nl pl ru sl sr-cyrl sv tk tr uk"),
            ((2, 3), "cs en et fr pt sk"),
        ] {
            for tag in tags.split(' ') {
                assert_eq!(hyph_lang(tag).map(hyph_bounds), Some(bounds), "{tag}");
            }
        }
    }
}

/// The hyphenation patterns of a language tag, or of the longest part of it that has some.
pub fn hyph_lang(name: &str) -> Option<Lang> {
    let name = name.to_lowercase().replace('_', "-");
    let (primary, subtags) = name.split_at(name.find('-').unwrap_or(name.len()));
    let name = primary_language(primary) + subtags;
    let mut tag = name.as_str();
    loop {
        if let Some(lang) = tagged_lang(tag) {
            return Some(lang);
        }
        tag = &tag[..tag.rfind('-')?];
    }
}

// Not `Lang::from_iso`: it takes neither the script (`sr-cyrl`) nor `kmr`, and takes tags that
// stay without hyphenation here (`el`, which may be polytonic, `sr`, `mn`, `no`, `sq`, `ku`).
fn tagged_lang(tag: &str) -> Option<Lang> {
    Some(match tag {
        "af" => Lang::Afrikaans,
        "as" => Lang::Assamese,
        "be" => Lang::Belarusian,
        "bg" => Lang::Bulgarian,
        "bn" => Lang::Bengali,
        "ca" => Lang::Catalan,
        "cs" => Lang::Czech,
        "da" => Lang::Danish,
        "de" => Lang::German,
        "el-monoton" => Lang::Greek,
        "en" => Lang::English,
        "es" => Lang::Spanish,
        "et" => Lang::Estonian,
        "fi" => Lang::Finnish,
        "fr" => Lang::French,
        "gl" => Lang::Galician,
        "gu" => Lang::Gujarati,
        "hi" => Lang::Hindi,
        "hr" => Lang::Croatian,
        "hu" => Lang::Hungarian,
        "is" => Lang::Icelandic,
        "it" => Lang::Italian,
        "ka" => Lang::Georgian,
        "kmr" => Lang::Kurmanji,
        "kn" => Lang::Kannada,
        "la" => Lang::Latin,
        "lt" => Lang::Lithuanian,
        "ml" => Lang::Malayalam,
        "mn-cyrl" => Lang::Mongolian,
        "mr" => Lang::Marathi,
        "nb" | "nn" => Lang::Norwegian,
        "nl" => Lang::Dutch,
        "or" => Lang::Oriya,
        "pa" => Lang::Panjabi,
        "pl" => Lang::Polish,
        "pt" => Lang::Portuguese,
        "ru" => Lang::Russian,
        "sa" => Lang::Sanskrit,
        "sk" => Lang::Slovak,
        "sl" => Lang::Slovenian,
        "sr-cyrl" => Lang::Serbian,
        "sv" => Lang::Swedish,
        "ta" => Lang::Tamil,
        "te" => Lang::Telugu,
        "tk" => Lang::Turkmen,
        "tr" => Lang::Turkish,
        "uk" => Lang::Ukrainian,
        _ => return None,
    })
}

/// Letters kept before and after a hyphen: those of the TeX patterns, which hypher's own
/// defaults don't all follow.
pub fn hyph_bounds(lang: Lang) -> (usize, usize) {
    match lang {
        Lang::French | Lang::Czech => (2, 3),
        Lang::Assamese
        | Lang::Bengali
        | Lang::Gujarati
        | Lang::Hindi
        | Lang::Kannada
        | Lang::Malayalam
        | Lang::Marathi
        | Lang::Oriya
        | Lang::Panjabi
        | Lang::Tamil
        | Lang::Telugu => (1, 1),
        Lang::Sanskrit => (1, 3),
        _ => lang.bounds(),
    }
}

pub static EM_SPACE_RATIOS: LazyLock<FxHashMap<char, f32>> = LazyLock::new(|| {
    [
        // En quad.
        ('\u{2000}', 0.5),
        // Em quad.
        ('\u{2001}', 1.0),
        // En space.
        ('\u{2002}', 0.5),
        // Em space.
        ('\u{2003}', 1.0),
        // Three-per-em space.
        ('\u{2004}', 0.33),
        // Four-per-em space.
        ('\u{2005}', 0.25),
        // Six-per-em space.
        ('\u{2006}', 0.16),
    ]
    .iter()
    .cloned()
    .collect()
});

pub static WORD_SPACE_RATIOS: LazyLock<FxHashMap<char, f32>> = LazyLock::new(|| {
    [
        // Tabulation
        ('\t', 4.0),
        // No-break space
        ('\u{00A0}', 1.0),
        // Narrow no-break space
        ('\u{202F}', 0.5),
        // Thin space.
        ('\u{2009}', 0.5),
        // Hair space.
        ('\u{200A}', 0.25),
    ]
    .iter()
    .cloned()
    .collect()
});

pub const FONT_SPACES: &str = " \u{2007}\u{2008}";
