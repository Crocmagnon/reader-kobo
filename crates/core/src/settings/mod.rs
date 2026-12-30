use crate::frontlight::LightLevels;
use crate::helpers::load_or_set_aside;
use crate::metadata::{SortMethod, TextAlign};
use crate::reader_hub::ui::on_trial;
use crate::wifi::WifiMode;
use anyhow::{format_err, Context, Error};
use fxhash::FxHashSet;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fmt::{self, Debug};
use std::io::ErrorKind;
use std::ops::Index;
use std::path::{Path, PathBuf};

pub const SETTINGS_PATH: &str = "Settings.toml";
pub const DEFAULT_FONT_PATH: &str = "/mnt/onboard/fonts";
pub const INTERNAL_CARD_ROOT: &str = "/mnt/onboard";
pub const EXTERNAL_CARD_ROOT: &str = "/mnt/sd";
pub const LOGO_SPECIAL_PATH: &str = "logo:";
pub const COVER_SPECIAL_PATH: &str = "cover:";
pub const COVER_FILL_SPECIAL_PATH: &str = "cover-fill:";
// Default font size in points.
pub const DEFAULT_FONT_SIZE: f32 = 11.0;
// Default margin width in millimeters.
pub const DEFAULT_MARGIN_WIDTH: i32 = 8;
// Default line height in ems.
pub const DEFAULT_LINE_HEIGHT: f32 = 1.2;
// Default font family name.
pub const DEFAULT_FONT_FAMILY: &str = "Libertinus Serif";
// Default text alignment.
pub const DEFAULT_TEXT_ALIGN: TextAlign = TextAlign::Left;
pub const HYPHEN_PENALTY: i32 = 50;
pub const STRETCH_TOLERANCE: f32 = 1.26;
// Minimum bottom margin in mm when progress bar is present
pub const PROGRESS_BAR_PADDING: f32 = 2.0;

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RotationLock {
    Landscape,
    Portrait,
    Current,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ButtonScheme {
    Natural,
    Inverted,
}

impl fmt::Display for ButtonScheme {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        Debug::fmt(self, f)
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IntermKind {
    Suspend,
    PowerOff,
    Share,
}

impl IntermKind {
    pub fn text(&self) -> &str {
        match self {
            IntermKind::Suspend => "En veille",
            IntermKind::PowerOff => "Éteint",
            IntermKind::Share => "Partage USB",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Intermissions {
    suspend: PathBuf,
    power_off: PathBuf,
    share: PathBuf,
}

impl Index<IntermKind> for Intermissions {
    type Output = PathBuf;

    fn index(&self, key: IntermKind) -> &Self::Output {
        match key {
            IntermKind::Suspend => &self.suspend,
            IntermKind::PowerOff => &self.power_off,
            IntermKind::Share => &self.share,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastBook {
    pub library: PathBuf,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    pub cover_image_gamma: f32,
    pub cover_image_cache_size: usize,
    pub resume_reading: bool,
    pub open_new_books_at_toc: bool,
    pub resume_in_book: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_book: Option<LastBook>,
    pub selected_library: usize,
    pub keyboard_layout: String,
    pub frontlight: bool,
    pub wifi: WifiMode,
    pub wifi_idle_off: f32,
    pub inverted: bool,
    pub sleep_cover: bool,
    pub auto_share: bool,
    pub suppress_screen_flash: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_lock: Option<RotationLock>,
    pub button_scheme: ButtonScheme,
    pub auto_suspend: f32,
    pub auto_power_off: f32,
    pub time_format: String,
    pub date_format: String,
    pub max_warmth: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_to_library: Option<String>,
    // Always written, even empty: a missing list would bring back the default libraries.
    #[serde(serialize_with = "persisted_libraries")]
    pub libraries: Vec<LibrarySettings>,
    pub intermissions: Intermissions,
    pub home: HomeSettings,
    pub reader: ReaderSettings,
    pub import: ImportSettings,
    pub dictionary: DictionarySettings,
    pub battery: BatterySettings,
    pub frontlight_levels: LightLevels,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<Theme>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub css_styles: Vec<CssStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reader_hub: Option<ReaderHubSettings>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ReaderHubSettings {
    pub url: String,
    pub token: String,
    pub library_path: PathBuf,
}

impl Default for ReaderHubSettings {
    fn default() -> Self {
        ReaderHubSettings {
            url: String::new(),
            token: String::new(),
            library_path: PathBuf::from("/mnt/onboard/.reader-hub"),
        }
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LibraryMode {
    Database,
    Filesystem,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct LibrarySettings {
    pub name: String,
    pub path: PathBuf,
    pub mode: LibraryMode,
    pub sort_method: SortMethod,
    pub first_column: FirstColumn,
    pub library_view: LibraryView,
    /// Declared at startup (the reader-hub library), never saved.
    #[serde(skip)]
    pub transient: bool,
}

fn persisted_libraries<S: serde::Serializer>(
    libraries: &[LibrarySettings],
    s: S,
) -> Result<S::Ok, S::Error> {
    s.collect_seq(libraries.iter().filter(|l| !l.transient))
}

impl Default for LibrarySettings {
    fn default() -> Self {
        LibrarySettings {
            name: "Unnamed".to_string(),
            path: env::current_dir()
                .ok()
                .unwrap_or_else(|| PathBuf::from("/")),
            mode: LibraryMode::Database,
            sort_method: SortMethod::Status,
            first_column: FirstColumn::TitleAndAuthor,
            library_view: LibraryView::Thumbnail,
            transient: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Theme {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size_relative: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_align: Option<TextAlign>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin_width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_document_css: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inverted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontlight: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontlight_levels: Option<LightLevels>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dismiss: Option<bool>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            name: "Unnamed".to_string(),
            font_family: None,
            font_size: None,
            font_weight: None,
            font_size_relative: None,
            text_align: None,
            margin_width: None,
            line_height: None,
            ignore_document_css: None,
            inverted: None,
            frontlight: None,
            frontlight_levels: None,
            dismiss: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct CssStyle {
    pub name: String,
    pub css: String,
}

impl Default for CssStyle {
    fn default() -> Self {
        CssStyle {
            name: "Unnamed".to_string(),
            css: "".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ImportSettings {
    pub unshare_trigger: bool,
    pub startup_trigger: bool,
    pub sync_metadata: bool,
    pub metadata_kinds: FxHashSet<String>,
    pub allowed_kinds: FxHashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct DictionarySettings {
    pub margin_width: i32,
    pub font_size: f32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub languages: BTreeMap<String, Vec<String>>,
}

impl Default for DictionarySettings {
    fn default() -> Self {
        DictionarySettings {
            font_size: 11.0,
            margin_width: 4,
            languages: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FirstColumn {
    TitleAndAuthor,
    FileName,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LibraryView {
    Thumbnail,
    Cover,
    TextOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct HomeSettings {
    pub address_bar: bool,
    pub navigation_bar: bool,
    pub max_levels: usize,
    pub max_trash_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct RefreshRateSettings {
    #[serde(flatten)]
    pub global: RefreshRatePair,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub by_kind: HashMap<String, RefreshRatePair>,
    pub chapter_start: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct RefreshRatePair {
    pub regular: u8,
    pub inverted: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ProgressBarSettings {
    pub enabled: bool,
    pub height: i32,
    pub horz_margin: i32,
    pub vert_margin: i32,
    pub show_clock: bool,
    pub book_turns: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ReaderSettings {
    pub finished: FinishedAction,
    pub south_east_corner: SouthEastCornerAction,
    pub bottom_right_gesture: BottomRightGestureAction,
    pub south_strip: SouthStripAction,
    pub west_strip: WestStripAction,
    pub east_strip: EastStripAction,
    pub strip_width: f32,
    pub corner_width: f32,
    pub font_path: String,
    pub font_family: String,
    pub font_size: f32,
    /// Signed outline strength in pixels at 300 DPI.
    pub font_weight: f32,
    pub min_font_size: f32,
    pub max_font_size: f32,
    pub text_align: TextAlign,
    pub margin_width: i32,
    pub min_margin_width: i32,
    pub max_margin_width: i32,
    pub line_height: f32,
    /// Maximum uncached continuation/boundary files to paginate for chapter turns (0 disables).
    #[serde(alias = "chapter-page-count-extra-files")]
    pub chapter_endpoint_lookahead_files: usize,
    pub idle_pagination: bool,
    pub continuous_fit_to_width: bool,
    pub ignore_document_css: bool,
    pub dithered_kinds: FxHashSet<String>,
    pub paragraph_breaker: ParagraphBreakerSettings,
    pub refresh_rate: RefreshRateSettings,
    pub progress_bar: ProgressBarSettings,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ParagraphBreakerSettings {
    pub hyphen_penalty: i32,
    pub stretch_tolerance: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct BatterySettings {
    pub warn: f32,
    pub power_off: f32,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FinishedAction {
    Notify,
    Close,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SouthEastCornerAction {
    NextPage,
    GoToPage,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BottomRightGestureAction {
    ToggleDithered,
    ToggleInverted,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SouthStripAction {
    ToggleBars,
    NextPage,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EastStripAction {
    PreviousPage,
    NextPage,
    None,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WestStripAction {
    PreviousPage,
    NextPage,
    None,
}

impl Default for RefreshRateSettings {
    fn default() -> Self {
        RefreshRateSettings {
            global: RefreshRatePair {
                regular: 8,
                inverted: 2,
            },
            by_kind: HashMap::new(),
            chapter_start: true,
        }
    }
}

impl Default for ProgressBarSettings {
    fn default() -> Self {
        ProgressBarSettings {
            enabled: true,
            height: 12,
            horz_margin: 20,
            vert_margin: 12,
            show_clock: true,
            book_turns: false,
        }
    }
}

impl Default for HomeSettings {
    fn default() -> Self {
        HomeSettings {
            address_bar: false,
            navigation_bar: true,
            max_levels: 3,
            max_trash_size: 32 * (1 << 20),
        }
    }
}

impl Default for ParagraphBreakerSettings {
    fn default() -> Self {
        ParagraphBreakerSettings {
            hyphen_penalty: HYPHEN_PENALTY,
            stretch_tolerance: STRETCH_TOLERANCE,
        }
    }
}

impl Default for ReaderSettings {
    fn default() -> Self {
        ReaderSettings {
            finished: FinishedAction::Close,
            south_east_corner: SouthEastCornerAction::GoToPage,
            bottom_right_gesture: BottomRightGestureAction::ToggleDithered,
            south_strip: SouthStripAction::ToggleBars,
            west_strip: WestStripAction::PreviousPage,
            east_strip: EastStripAction::NextPage,
            strip_width: 0.6,
            corner_width: 0.4,
            font_path: DEFAULT_FONT_PATH.to_string(),
            font_family: DEFAULT_FONT_FAMILY.to_string(),
            font_size: DEFAULT_FONT_SIZE,
            font_weight: 0.0,
            min_font_size: DEFAULT_FONT_SIZE / 2.0,
            max_font_size: 3.0 * DEFAULT_FONT_SIZE / 2.0,
            text_align: DEFAULT_TEXT_ALIGN,
            margin_width: DEFAULT_MARGIN_WIDTH,
            min_margin_width: DEFAULT_MARGIN_WIDTH.saturating_sub(8),
            max_margin_width: DEFAULT_MARGIN_WIDTH.saturating_add(2),
            line_height: DEFAULT_LINE_HEIGHT,
            chapter_endpoint_lookahead_files: 3,
            idle_pagination: true,
            continuous_fit_to_width: true,
            ignore_document_css: false,
            dithered_kinds: ["cbz", "png", "jpg", "jpeg"]
                .iter()
                .map(|k| k.to_string())
                .collect(),
            paragraph_breaker: ParagraphBreakerSettings::default(),
            refresh_rate: RefreshRateSettings::default(),
            progress_bar: ProgressBarSettings::default(),
        }
    }
}

impl Default for ImportSettings {
    fn default() -> Self {
        ImportSettings {
            unshare_trigger: true,
            startup_trigger: true,
            sync_metadata: true,
            metadata_kinds: ["epub", "pdf"].iter().map(|k| k.to_string()).collect(),
            allowed_kinds: ["pdf", "epub", "fb2", "txt", "xps", "oxps", "mobi", "cbz"]
                .iter()
                .map(|k| k.to_string())
                .collect(),
        }
    }
}

impl Default for BatterySettings {
    fn default() -> Self {
        BatterySettings {
            warn: 10.0,
            power_off: 3.0,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            cover_image_gamma: 1.2,
            cover_image_cache_size: 12,
            resume_reading: true,
            open_new_books_at_toc: false,
            resume_in_book: false,
            last_book: None,
            selected_library: 0,
            libraries: vec![
                LibrarySettings {
                    name: "On Board".to_string(),
                    path: PathBuf::from(INTERNAL_CARD_ROOT),
                    .. Default::default()
                },
                LibrarySettings {
                    name: "Removable".to_string(),
                    path: PathBuf::from(EXTERNAL_CARD_ROOT),
                    .. Default::default()
                },
                LibrarySettings {
                    name: "Dropbox".to_string(),
                    path: PathBuf::from("/mnt/onboard/.kobo/dropbox"),
                    .. Default::default()
                },
                LibrarySettings {
                    name: "KePub".to_string(),
                    path: PathBuf::from("/mnt/onboard/.kobo/kepub"),
                    .. Default::default()
                },
            ],
            keyboard_layout: "English".to_string(),
            frontlight: true,
            wifi: WifiMode::default(),
            wifi_idle_off: 3.0,
            inverted: false,
            sleep_cover: true,
            auto_share: false,
            suppress_screen_flash: true,
            rotation_lock: None,
            button_scheme: ButtonScheme::Natural,
            auto_suspend: 30.0,
            auto_power_off: 3.0,
            time_format: "%H:%M".to_string(),
            date_format: "%A, %B %-d, %Y".to_string(),
            intermissions: Intermissions {
                suspend: PathBuf::from(COVER_SPECIAL_PATH),
                power_off: PathBuf::from(LOGO_SPECIAL_PATH),
                share: PathBuf::from(LOGO_SPECIAL_PATH),
            },
            home: HomeSettings::default(),
            reader: ReaderSettings::default(),
            import: ImportSettings::default(),
            dictionary: DictionarySettings::default(),
            battery: BatterySettings::default(),
            frontlight_levels: LightLevels::default(),
            max_warmth: 100.0,
            save_to_library: None,
            themes: vec![
                Theme {
                    name: "Comfy".to_string(),
                    font_size: Some(15.0),
                    line_height: Some(1.25),
                    margin_width: Some(6),
                    .. Default::default()
                },
                Theme {
                    name: "Compact".to_string(),
                    font_size: Some(13.0),
                    line_height: Some(1.1),
                    margin_width: Some(3),
                    .. Default::default()
                },
                Theme {
                    name: "Bed time".to_string(),
                    font_size: Some(14.0),
                    inverted: Some(false),
                    frontlight: Some(true),
                    frontlight_levels: Some(
                        LightLevels {
                            intensity: 10.0,
                            warmth: 50.0,
                        }
                    ),
                    .. Default::default()
                },
            ],
            reader_hub: None,
            css_styles: vec![
                CssStyle {
                    name: "Main paragraph".to_string(),
                    css: "margin:0; padding:0; text-indent:1.5em; text-align:%textalign%; font-size:%fontsize%; line-height:%lineheight%;".to_string(),
                },
                CssStyle {
                    name: "Opening paragraph".to_string(),
                    css: "margin:2em 0 0 0; padding:0; text-indent:0; text-align:%textalign%; font-size:%fontsize%; line-height:%lineheight%;".to_string(),
                },
                CssStyle {
                    name: "Force preferences".to_string(),
                    css: "font-family:serif; text-align:%textalign%; font-size:%fontsize%; line-height:%lineheight%;".to_string(),
                },
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontlight_presets_of_an_earlier_version_load_and_are_forgotten() {
        let settings: Settings = toml::from_str(
            "[[frontlight-presets]]\ntimestamp = 480\n\n\
             [frontlight-presets.frontlightLevels]\nintensity = 10.0\nwarmth = 0.0\n",
        )
        .unwrap();
        assert!(!toml::to_string(&settings)
            .unwrap()
            .contains("frontlight-presets"));
    }

    #[test]
    fn sketch_and_calculator_settings_of_an_earlier_version_load_and_are_forgotten() {
        let settings: Settings = toml::from_str(
            "[sketch]\nsave-path = \"Drawings\"\nnotify-success = false\n\n\
             [sketch.pen]\nsize = 7\ncolor = { gray = 0 }\n\n\
             [calculator]\nfont-size = 9.0\nmargin-width = 3\nhistory-size = 10\n",
        )
        .unwrap();
        let saved = toml::to_string(&settings).unwrap();
        assert!(
            !saved.contains("sketch") && !saved.contains("calculator"),
            "{saved}"
        );
    }

    #[test]
    fn translate_and_wikipedia_settings_of_an_earlier_version_load_and_are_forgotten() {
        let dir = crate::reader_hub::test_support::TempDir::new("settings-translate");
        let path = dir.join("Settings.toml");
        std::fs::write(
            &path,
            "google-translate-server = \"https://translate.google.fr\"\n\
             wikipedia-languages = [\"fr\", \"en\"]\nlanguages = [\"fr\"]\nauto-suspend = 12.0\n\n\
             [reader]\nfont-size = 14.0\n\n\
             [dictionary.languages]\n\"WikDict fr-en\" = [\"fr\"]\n",
        )
        .unwrap();
        let (settings, message) = load_settings(&path).unwrap();
        assert_eq!(message, None);
        assert!(path.exists() && !dir.join("Settings.toml.bad").exists());
        assert_eq!(
            (settings.auto_suspend, settings.reader.font_size),
            (12.0, 14.0)
        );
        assert_eq!(settings.dictionary.languages["WikDict fr-en"], ["fr"]);
        let saved = toml::to_string(&settings).unwrap();
        for key in [
            "google-translate-server",
            "wikipedia-languages",
            "\nlanguages = ",
        ] {
            assert!(!saved.contains(key), "{saved}");
        }
    }

    #[test]
    fn hooks_and_url_queue_of_an_earlier_version_load_and_are_forgotten() {
        let dir = crate::reader_hub::test_support::TempDir::new("settings-hooks");
        let path = dir.join("Settings.toml");
        std::fs::write(&path,
            "external-urls-queue = \"bin/article_fetcher/urls.txt\"\nauto-suspend = 12.0\n\n\
             [[libraries]]\nname = \"On Board\"\npath = \"/mnt/onboard\"\nsort-method = \"opened\"\n\n\
             [[libraries.hooks]]\npath = \"Articles\"\nprogram = \"bin/article_fetcher/article_fetcher\"\n\
             sort-method = \"added\"\nfirst-column = \"title-and-author\"\nlibrary-view = \"thumbnail\"\n\n\
             [reader]\nfont-size = 14.0\n").unwrap();
        let (settings, message) = load_settings(&path).unwrap();
        assert_eq!(message, None);
        assert!(path.exists() && !dir.join("Settings.toml.bad").exists());
        assert_eq!(
            (settings.auto_suspend, settings.reader.font_size),
            (12.0, 14.0)
        );
        assert_eq!(settings.libraries.len(), 1);
        assert_eq!(
            (
                settings.libraries[0].name.as_str(),
                settings.libraries[0].sort_method
            ),
            ("On Board", SortMethod::Opened)
        );
        let saved = toml::to_string(&settings).unwrap();
        assert!(
            !saved.contains("hooks") && !saved.contains("external-urls-queue"),
            "{saved}"
        );
    }

    /// The reader has no themes any more: the list is kept for who goes back to Plato.
    #[test]
    fn themes_survive_and_the_line_height_gradient_is_forgotten() {
        let settings: Settings = toml::from_str(
            "[reader]\nline-height-gradient = 0.05\n\n[[themes]]\nname = \"Mine\"\nfont-size = 14.0\n").unwrap();
        let saved = toml::to_string(&settings).unwrap();
        assert!(!saved.contains("line-height-gradient"), "{saved}");
        let reread: Settings = toml::from_str(&saved).unwrap();
        assert_eq!(reread.themes.len(), 1);
        assert_eq!(
            (reread.themes[0].name.as_str(), reread.themes[0].font_size),
            ("Mine", Some(14.0))
        );
    }

    #[test]
    fn wifi_parses_off() {
        let s: Settings = toml::from_str("wifi = \"off\"").unwrap();
        assert_eq!(s.wifi, WifiMode::Off);
    }

    #[test]
    fn wifi_defaults() {
        let s: Settings = toml::from_str("").unwrap();
        assert_eq!(s.wifi, WifiMode::OnDemand);
        assert_eq!(s.wifi_idle_off, 3.0);
    }

    #[test]
    fn wifi_serializes_as_string() {
        let out = toml::to_string(&Settings::default()).unwrap();
        assert!(out.contains("wifi = \"on-demand\""), "{out}");
    }

    #[test]
    fn sample_settings_parse() {
        let s: Settings =
            toml::from_str(include_str!("../../../../contrib/Settings-sample.toml")).unwrap();
        assert_eq!(s.wifi, WifiMode::OnDemand);
    }
}

#[cfg(test)]
mod cover_cache_tests {
    use super::Settings;

    #[test]
    fn cache_size_defaults_and_round_trips() {
        let defaults: Settings = toml::from_str("").unwrap();
        assert_eq!(defaults.cover_image_cache_size, 12);
        for size in [0, 4, 32] {
            let settings: Settings =
                toml::from_str(&format!("cover-image-cache-size = {size}")).unwrap();
            assert_eq!(settings.cover_image_cache_size, size);
            let saved = toml::to_string(&settings).unwrap();
            assert_eq!(
                toml::from_str::<Settings>(&saved)
                    .unwrap()
                    .cover_image_cache_size,
                size
            );
        }
    }
}

#[cfg(test)]
mod open_new_books_at_toc_tests {
    use super::Settings;

    #[test]
    fn defaults_to_disabled_and_can_be_enabled() {
        assert!(
            !toml::from_str::<Settings>("")
                .unwrap()
                .open_new_books_at_toc
        );
        let settings: Settings = toml::from_str("open-new-books-at-toc = true").unwrap();
        assert!(settings.open_new_books_at_toc);
        let saved = toml::to_string(&settings).unwrap();
        assert!(
            toml::from_str::<Settings>(&saved)
                .unwrap()
                .open_new_books_at_toc
        );
    }
}

#[cfg(test)]
mod chapter_page_count_tests {
    use super::ReaderSettings;

    #[test]
    fn continuation_budget_defaults_and_round_trips() {
        let defaults: ReaderSettings = toml::from_str("").unwrap();
        assert_eq!(defaults.chapter_endpoint_lookahead_files, 3);
        assert!(defaults.idle_pagination);
        assert!(
            !toml::from_str::<ReaderSettings>("idle-pagination = false")
                .unwrap()
                .idle_pagination
        );
        for limit in [0, 1, 4] {
            let settings: ReaderSettings =
                toml::from_str(&format!("chapter-endpoint-lookahead-files = {limit}")).unwrap();
            let saved = toml::to_string(&settings).unwrap();
            let restored: ReaderSettings = toml::from_str(&saved).unwrap();
            assert_eq!(restored.chapter_endpoint_lookahead_files, limit);
            let old: ReaderSettings =
                toml::from_str(&format!("chapter-page-count-extra-files = {limit}")).unwrap();
            assert_eq!(old.chapter_endpoint_lookahead_files, limit);
            assert!(saved.contains("chapter-endpoint-lookahead-files"));
        }
    }
}

/// The settings saved at `path`, the default ones without that file. An unreadable or empty file
/// is set aside and the default ones used: the message is then for the reader. A version on trial
/// fails instead, to be rolled back.
pub fn load_settings(path: &Path) -> Result<(Settings, Option<String>), Error> {
    let parse = |bytes: &[u8]| -> Result<Settings, Error> {
        let text = std::str::from_utf8(bytes)?;
        // TOML reads it as all defaults.
        if text.trim().is_empty() {
            return Err(format_err!("empty file"));
        }
        toml::from_str(text).map_err(Into::into)
    };
    match load_or_set_aside(path, on_trial(), parse) {
        Ok(Ok(settings)) => Ok((settings, None)),
        Ok(Err(bad)) => {
            let name = bad.file_name().unwrap_or_default().to_string_lossy();
            Ok((
                Settings::default(),
                Some(format!("Réglages illisibles, gardés dans {name}")),
            ))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok((Settings::default(), None)),
        Err(e) => Err(e).context("can't load settings"),
    }
}

#[cfg(test)]
mod load_tests {
    use super::*;
    use crate::reader_hub::test_support::TempDir;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn unreadable_settings_are_set_aside() {
        let dir = TempDir::new("settings-bad");
        let path = dir.join("Settings.toml");
        for content in [
            &b""[..],
            b" \n",
            b"selected-library = ",
            b"\0\0\0\0",
            b"\xff\xfe",
        ] {
            fs::write(&path, content).unwrap();
            let (settings, message) = load_settings(&path).unwrap();
            assert_eq!(
                settings.libraries.len(),
                Settings::default().libraries.len()
            );
            assert!(message.is_some(), "nothing to tell for {content:?}");
            assert!(!path.exists());
            assert_eq!(fs::read(dir.join("Settings.toml.bad")).unwrap(), content);
            fs::remove_file(dir.join("Settings.toml.bad")).unwrap();
        }
    }

    #[test]
    fn a_file_already_set_aside_is_kept() {
        let dir = TempDir::new("settings-bad-twice");
        let path = dir.join("Settings.toml");
        for (content, name) in [
            ("first =", "Settings.toml.bad"),
            ("second =", "Settings.toml.bad.1"),
            ("third =", "Settings.toml.bad.2"),
        ] {
            fs::write(&path, content).unwrap();
            let (_, message) = load_settings(&path).unwrap();
            assert_eq!(
                message,
                Some(format!("Réglages illisibles, gardés dans {name}"))
            );
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), content);
        }
        assert_eq!(
            fs::read_to_string(dir.join("Settings.toml.bad")).unwrap(),
            "first ="
        );
    }

    #[test]
    fn settings_that_cannot_be_read_stay_in_place() {
        let dir = TempDir::new("settings-denied");
        let path = dir.join("Settings.toml");
        fs::write(&path, "selected-library = 0").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(load_settings(&path).is_err());
        assert!(path.exists() && !dir.join("Settings.toml.bad").exists());
    }

    #[test]
    fn missing_settings_are_the_default_ones() {
        let dir = TempDir::new("settings-missing");
        let (_, message) = load_settings(&dir.join("Settings.toml")).unwrap();
        assert!(message.is_none());
    }
}
