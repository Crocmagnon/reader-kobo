mod freetype_sys;
mod harfbuzz_sys;

use self::freetype_sys::*;
use self::harfbuzz_sys::*;

use crate::color::Color;
use crate::device::CURRENT_DEVICE;
use crate::framebuffer::Framebuffer;
use crate::geom::{Point, Vec2};
use anyhow::{format_err, Error};
use bitflags::bitflags;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::rc::Rc;
use std::str;
use std::sync::LazyLock;
use thiserror::Error;
use walkdir::WalkDir;

// Font sizes in 1/64th of a point
// pub const FONT_SIZES: [u32; 3] = [349, 524, 629];
pub const FONT_SIZES: [u32; 3] = [460, 600, 768];

pub const KEYBOARD_FONT_SIZES: [u32; 2] = [337, 843];

pub const DISPLAY_FONT_SIZE: u32 = 2516;

pub const NORMAL_STYLE: Style = Style {
    family: Family::SansSerif,
    variant: Variant::REGULAR,
    size: FONT_SIZES[1],
};

pub const SMALL_STYLE: Style = Style {
    family: Family::SansSerif,
    variant: Variant::REGULAR,
    size: FONT_SIZES[0],
};

pub const SPECIAL_STYLE: Style = Style {
    family: Family::Serif,
    variant: Variant::ITALIC,
    size: FONT_SIZES[1],
};

pub const KBD_CHAR: Style = Style {
    family: Family::Keyboard,
    variant: Variant::REGULAR,
    size: KEYBOARD_FONT_SIZES[1],
};

pub const KBD_LABEL: Style = Style {
    family: Family::Keyboard,
    variant: Variant::REGULAR,
    size: FONT_SIZES[0],
};

pub const DISPLAY_STYLE: Style = Style {
    family: Family::Display,
    variant: Variant::REGULAR,
    size: DISPLAY_FONT_SIZE,
};

pub static MD_TITLE: LazyLock<Style> = LazyLock::new(|| {
    // Compute the ratio between the physical width of the
    // current device and that of the Aura ONE.
    let ratio = (CURRENT_DEVICE.dims.0 as f32 * 300.0) / (CURRENT_DEVICE.dpi as f32 * 1404.0);
    let size = ((FONT_SIZES[2] as f32 * ratio) as u32).clamp(FONT_SIZES[1], FONT_SIZES[2]);
    Style {
        family: Family::Serif,
        variant: Variant::REGULAR,
        size,
    }
});

pub const MD_AUTHOR: Style = Style {
    family: Family::Serif,
    variant: Variant::ITALIC,
    size: FONT_SIZES[1],
};

pub const MD_YEAR: Style = MD_SIZE;

pub const MD_KIND: Style = Style {
    family: Family::SansSerif,
    variant: Variant::BOLD,
    size: FONT_SIZES[0],
};

pub const MD_SIZE: Style = Style {
    family: Family::SansSerif,
    variant: Variant::REGULAR,
    size: FONT_SIZES[0],
};

pub const MD_TITLE_SMALL: Style = Style {
    family: Family::SansSerif,
    variant: Variant::REGULAR,
    size: FONT_SIZES[0],
};

pub const MD_AUTHOR_SMALL: Style = Style {
    family: Family::SansSerif,
    variant: Variant::ITALIC,
    size: FONT_SIZES[0],
};

// Large: read while the fast refresh of a drag draws it without grey.
pub const SLIDER_VALUE: Style = Style {
    family: Family::SansSerif,
    variant: Variant::REGULAR,
    size: FONT_SIZES[2],
};

pub struct FontFamily {
    pub regular: Font,
    pub italic: Font,
    pub bold: Font,
    pub bold_italic: Font,
}

// The font files of a directory, without those the Kobo software keeps in its `kobo` folder.
fn font_paths(search_path: &Path) -> Result<Vec<PathBuf>, Error> {
    let kobo = search_path.join("kobo");
    Ok(WalkDir::new(search_path)
        .min_depth(1)
        .into_iter()
        .filter_entry(|e| !e.is_hidden() && e.path() != kobo)
        .filter_map(Result::ok)
        .map(|e| e.into_path())
        .filter(|path| path.extension().is_some_and(|e| e == "ttf" || e == "otf"))
        .collect())
}

pub fn family_names<P: AsRef<Path>>(search_path: P) -> Result<BTreeSet<String>, Error> {
    if !search_path.as_ref().exists() {
        return Err(format_err!("the search path doesn't exist"));
    }

    let opener = FontOpener::new()?;
    let mut families = BTreeSet::new();

    for path in font_paths(search_path.as_ref())? {
        if let Ok(font) = opener
            .open(&path)
            .map_err(|e| eprintln!("Can't open '{}': {:#}.", path.display(), e))
        {
            if let Some(family_name) = font.family_name() {
                families.insert(family_name.to_string());
            } else {
                eprintln!("Can't get the family name of '{}'.", path.display());
            }
        }
    }

    Ok(families)
}

impl FontFamily {
    pub fn from_name<P: AsRef<Path>>(
        family_name: &str,
        search_path: P,
    ) -> Result<FontFamily, Error> {
        let opener = FontOpener::new()?;
        let mut styles = FxHashMap::default();

        for path in font_paths(search_path.as_ref())? {
            if let Ok(font) = opener
                .open(&path)
                .map_err(|e| eprintln!("Can't open '{}': {:#}.", path.display(), e))
            {
                if font.family_name() == Some(family_name) {
                    styles.insert(
                        font.style_name()
                            .map(String::from)
                            .unwrap_or_else(|| "Regular".to_string()),
                        path,
                    );
                }
            }
        }

        let regular_path = if styles.len() == 1 {
            styles.values().next().expect("there is exactly one style")
        } else {
            styles
                .get("Regular")
                .or_else(|| styles.get("Roman"))
                .or_else(|| styles.get("Book"))
                .ok_or_else(|| format_err!("can't find regular style"))?
        };
        let italic_path = styles
            .get("Italic")
            .or_else(|| styles.get("Book Italic"))
            .or_else(|| styles.get("Regular Italic"))
            .unwrap_or(regular_path);
        let bold_path = styles
            .get("Bold")
            .or_else(|| styles.get("Semibold"))
            .or_else(|| styles.get("SemiBold"))
            .or_else(|| styles.get("Medium"))
            .unwrap_or(regular_path);
        let bold_italic_path = styles
            .get("Bold Italic")
            .or_else(|| styles.get("SemiBold Italic"))
            .or_else(|| styles.get("Medium Italic"))
            .unwrap_or(italic_path);
        Ok(FontFamily {
            regular: opener.open(regular_path)?,
            italic: opener.open(italic_path)?,
            bold: opener.open(bold_path)?,
            bold_italic: opener.open(bold_italic_path)?,
        })
    }
}

pub struct Fonts {
    pub sans_serif: FontFamily,
    pub serif: FontFamily,
    pub monospace: FontFamily,
    pub keyboard: Font,
    pub display: Font,
}

impl Fonts {
    pub fn load() -> Result<Fonts, Error> {
        let opener = FontOpener::new()?;
        let mut fonts = Fonts {
            sans_serif: if Path::new("fonts/sans-Regular.ttf").exists() {
                FontFamily {
                    regular: opener.open("fonts/sans-Regular.ttf")?,
                    italic: opener.open("fonts/sans-Italic.ttf")?,
                    bold: opener.open("fonts/sans-Bold.ttf")?,
                    bold_italic: opener.open("fonts/sans-BoldItalic.ttf")?,
                }
            } else {
                FontFamily {
                    regular: opener.open("fonts/NotoSans-Regular.ttf")?,
                    italic: opener.open("fonts/NotoSans-Italic.ttf")?,
                    bold: opener.open("fonts/NotoSans-Bold.ttf")?,
                    bold_italic: opener.open("fonts/NotoSans-BoldItalic.ttf")?,
                }
            },
            serif: if Path::new("fonts/serif-Regular.ttf").exists() {
                FontFamily {
                    regular: opener.open("fonts/serif-Regular.ttf")?,
                    italic: opener.open("fonts/serif-Italic.ttf")?,
                    bold: opener.open("fonts/serif-Bold.ttf")?,
                    bold_italic: opener.open("fonts/serif-BoldItalic.ttf")?,
                }
            } else {
                FontFamily {
                    regular: opener.open("fonts/NotoSerif-Regular.ttf")?,
                    italic: opener.open("fonts/NotoSerif-Italic.ttf")?,
                    bold: opener.open("fonts/NotoSerif-Bold.ttf")?,
                    bold_italic: opener.open("fonts/NotoSerif-BoldItalic.ttf")?,
                }
            },
            monospace: if Path::new("fonts/monospace-Regular.ttf").exists() {
                FontFamily {
                    regular: opener.open("fonts/monospace-Regular.ttf")?,
                    italic: opener.open("fonts/monospace-Italic.ttf")?,
                    bold: opener.open("fonts/monospace-Regular.ttf")?,
                    bold_italic: opener.open("fonts/monospace-Italic.ttf")?,
                }
            } else {
                FontFamily {
                    regular: opener.open("fonts/SourceCodeVariable-Roman.otf")?,
                    italic: opener.open("fonts/SourceCodeVariable-Italic.otf")?,
                    bold: opener.open("fonts/SourceCodeVariable-Roman.otf")?,
                    bold_italic: opener.open("fonts/SourceCodeVariable-Italic.otf")?,
                }
            },
            keyboard: opener.open("fonts/VarelaRound-Regular.ttf")?,
            display: opener.open("fonts/Cormorant-Regular.ttf")?,
        };
        fonts.monospace.bold.set_variations(&["wght=600"]);
        fonts.monospace.bold_italic.set_variations(&["wght=600"]);
        Ok(fonts)
    }
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct Variant: u8 {
        const REGULAR = 0;
        const ITALIC = 1;
        const BOLD = 2;
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Family {
    SansSerif,
    Serif,
    Keyboard,
    Display,
}

pub struct Style {
    family: Family,
    variant: Variant,
    pub size: u32,
}

pub fn font_from_variant(family: &mut FontFamily, variant: Variant) -> &mut Font {
    if variant.contains(Variant::ITALIC | Variant::BOLD) {
        &mut family.bold_italic
    } else if variant.contains(Variant::ITALIC) {
        &mut family.italic
    } else if variant.contains(Variant::BOLD) {
        &mut family.bold
    } else {
        &mut family.regular
    }
}

pub fn font_from_style<'a>(fonts: &'a mut Fonts, style: &Style, dpi: u16) -> &'a mut Font {
    let font = match style.family {
        Family::SansSerif => {
            let family = &mut fonts.sans_serif;
            font_from_variant(family, style.variant)
        }
        Family::Serif => {
            let family = &mut fonts.serif;
            font_from_variant(family, style.variant)
        }
        Family::Keyboard => &mut fonts.keyboard,
        Family::Display => &mut fonts.display,
    };
    font.set_size(style.size, dpi);
    font
}

// For the characters the fonts in use lack. No Chinese, Japanese or Korean font: such a text
// shows only if the book brings its own.
// `static`, not `const`: each font is in the binary once.
static ARABIC: &[u8] = include_bytes!("../../fallback-fonts/NotoNaskhArabic-Regular.otf");
static ARMENIAN: &[u8] = include_bytes!("../../fallback-fonts/NotoSerifArmenian-Regular.otf");
static DEVANAGARI: &[u8] = include_bytes!("../../fallback-fonts/NotoSerifDevanagari-Regular.otf");
static GEORGIAN: &[u8] = include_bytes!("../../fallback-fonts/NotoSerifGeorgian-Regular.otf");
static HEBREW: &[u8] = include_bytes!("../../fallback-fonts/NotoSerifHebrew-Regular.otf");
static THAI: &[u8] = include_bytes!("../../fallback-fonts/NotoSerifThai-Regular.otf");
static MATHS: &[u8] = include_bytes!("../../fallback-fonts/NotoSansMath-Regular.otf");
static MUSIC: &[u8] = include_bytes!("../../fallback-fonts/NotoMusic-Regular.otf");
static SYMBOLS: &[u8] = include_bytes!("../../fallback-fonts/NotoSansSymbols-Regular.otf");
static SYMBOLS_2: &[u8] = include_bytes!("../../fallback-fonts/NotoSansSymbols2-Regular.otf");
static EMOJI: &[u8] = include_bytes!("../../fallback-fonts/NotoEmoji-Regular.ttf");
static SERIF: &[u8] = include_bytes!("../../../../fonts/NotoSerif-Regular.ttf");
static BOXES: &[u8] = include_bytes!("../../../../fonts/SourceCodeVariable-Roman.otf");

pub(crate) static FALLBACK_FONTS: [&[u8]; 13] = [
    ARABIC, ARMENIAN, DEVANAGARI, GEORGIAN, HEBREW, THAI, MATHS, MUSIC, SYMBOLS, SYMBOLS_2, EMOJI,
    SERIF, BOXES,
];

#[inline]
fn font_data_from_script(script: HbScript) -> &'static [u8] {
    match script {
        HB_SCRIPT_ARABIC => ARABIC,
        HB_SCRIPT_ARMENIAN => ARMENIAN,
        HB_SCRIPT_DEVANAGARI => DEVANAGARI,
        HB_SCRIPT_GEORGIAN => GEORGIAN,
        HB_SCRIPT_HEBREW => HEBREW,
        HB_SCRIPT_THAI => THAI,
        HB_SYMBOL_MATHS => MATHS,
        HB_SYMBOL_MUSIC => MUSIC,
        HB_SYMBOL_MISC_ONE => SYMBOLS,
        HB_SCRIPT_BRAILLE | HB_SYMBOL_MISC_TWO => SYMBOLS_2,
        HB_SYMBOL_EMOJI => EMOJI,
        HB_SYMBOL_BOXES => BOXES,
        _ => SERIF,
    }
}

#[inline]
fn script_from_code(code: u32) -> HbScript {
    // Can be updated when the font changes by comparing the expanded output of
    // `ttfdump -t cmap` for each font.
    match code {
        0x2500..=0x259F => HB_SYMBOL_BOXES,

        0x2032..=0x2037
        | 0x2057
        | 0x20D0..=0x20DC
        | 0x20E1
        | 0x20E5..=0x20EF
        | 0x2102
        | 0x210A..=0x210E
        | 0x2110..=0x2112
        | 0x2115
        | 0x2119..=0x211D
        | 0x2124
        | 0x2128
        | 0x212C
        | 0x212D
        | 0x212F..=0x2131
        | 0x2133..=0x2138
        | 0x213C..=0x2140
        | 0x2145..=0x2149
        | 0x2190..=0x21AE
        | 0x21B0..=0x21E5
        | 0x21F1
        | 0x21F2
        | 0x21F4..=0x22FF
        | 0x2308..=0x230B
        | 0x2310
        | 0x2319
        | 0x231C..=0x2321
        | 0x2336..=0x237A
        | 0x237C
        | 0x2395
        | 0x239B..=0x23B6
        | 0x23D0
        | 0x23DC..=0x23E1
        | 0x2474
        | 0x2475
        | 0x25AF
        | 0x25B3
        | 0x25B7
        | 0x25BD
        | 0x25C1
        | 0x25CA
        | 0x25CC
        | 0x25FB
        | 0x266D..=0x266F
        | 0x27C0..=0x27FF
        | 0x2900..=0x2AFF
        | 0x2B0E..=0x2B11
        | 0x2B30..=0x2B4C
        | 0x2BFE
        | 0xFF5B
        | 0xFF5D
        | 0x1D400..=0x1D454
        | 0x1D456..=0x1D49C
        | 0x1D49E
        | 0x1D49F
        | 0x1D4A2
        | 0x1D4A5
        | 0x1D4A6
        | 0x1D4A9..=0x1D4AC
        | 0x1D4AE..=0x1D4B9
        | 0x1D4BB
        | 0x1D4BD..=0x1D4C3
        | 0x1D4C5..=0x1D505
        | 0x1D507..=0x1D50A
        | 0x1D50D..=0x1D514
        | 0x1D516..=0x1D51C
        | 0x1D51E..=0x1D539
        | 0x1D53B..=0x1D53E
        | 0x1D540..=0x1D544
        | 0x1D546
        | 0x1D54A..=0x1D550
        | 0x1D552..=0x1D6A5
        | 0x1D6A8..=0x1D7CB
        | 0x1D7CE..=0x1D7FF
        | 0x1EE00..=0x1EE03
        | 0x1EE05..=0x1EE1F
        | 0x1EE21
        | 0x1EE22
        | 0x1EE24
        | 0x1EE27
        | 0x1EE29..=0x1EE32
        | 0x1EE34..=0x1EE37
        | 0x1EE39
        | 0x1EE3B
        | 0x1EE42
        | 0x1EE47
        | 0x1EE49
        | 0x1EE4B
        | 0x1EE4D..=0x1EE4F
        | 0x1EE51
        | 0x1EE52
        | 0x1EE54
        | 0x1EE57
        | 0x1EE59
        | 0x1EE5B
        | 0x1EE5D
        | 0x1EE5F
        | 0x1EE61
        | 0x1EE62
        | 0x1EE64
        | 0x1EE67..=0x1EE6A
        | 0x1EE6C..=0x1EE72
        | 0x1EE74..=0x1EE77
        | 0x1EE79..=0x1EE7C
        | 0x1EE7E
        | 0x1EE80..=0x1EE89
        | 0x1EE8B..=0x1EE9B
        | 0x1EEA1..=0x1EEA3
        | 0x1EEA5..=0x1EEA9
        | 0x1EEAB..=0x1EEBB
        | 0x1EEF0
        | 0x1EEF1 => HB_SYMBOL_MATHS,

        0x1D000..=0x1D0F5 | 0x1D100..=0x1D126 | 0x1D129..=0x1D1E8 | 0x1D200..=0x1D245 => {
            HB_SYMBOL_MUSIC
        }

        0x20DD..=0x20E0
        | 0x20E2..=0x20E4
        | 0x2160..=0x2183
        | 0x2185..=0x2188
        | 0x218A
        | 0x218B
        | 0x2300..=0x230F
        | 0x2311..=0x2315
        | 0x2317
        | 0x2322
        | 0x2323
        | 0x2329
        | 0x232A
        | 0x232C..=0x2335
        | 0x2380..=0x2394
        | 0x2396..=0x239A
        | 0x23BE..=0x23CD
        | 0x23D1..=0x23DB
        | 0x23E2..=0x23E8
        | 0x2460..=0x24FF
        | 0x260A..=0x260D
        | 0x2613
        | 0x2624..=0x262F
        | 0x2638..=0x263B
        | 0x263D..=0x2653
        | 0x2669..=0x267E
        | 0x2690..=0x269D
        | 0x26A2..=0x26A9
        | 0x26AD..=0x26BC
        | 0x26CE
        | 0x26E2..=0x26FF
        | 0x271D..=0x2721
        | 0x2776..=0x2793
        | 0x1F100..=0x1F10C
        | 0x1F110..=0x1F12F
        | 0x1F130..=0x1F16C
        | 0x1F170..=0x1F190
        | 0x1F19B..=0x1F1AC
        | 0x1F546..=0x1F549
        | 0x1F54F
        | 0x1F610
        | 0x1F700..=0x1F773 => HB_SYMBOL_MISC_ONE,

        0x2022
        | 0x21AF
        | 0x21E6..=0x21F0
        | 0x21F3
        | 0x2316
        | 0x2318
        | 0x231A
        | 0x231B
        | 0x2324..=0x2328
        | 0x232B
        | 0x237B
        | 0x237D..=0x237F
        | 0x23CE
        | 0x23CF
        | 0x23E9
        | 0x23ED..=0x23EF
        | 0x23F1..=0x23FF
        | 0x2400..=0x2426
        | 0x2440..=0x244A
        | 0x25A0..=0x2609
        | 0x260E..=0x2612
        | 0x2614..=0x2623
        | 0x2630..=0x2637
        | 0x263C
        | 0x2654..=0x2668
        | 0x267F..=0x268F
        | 0x269E..=0x26A1
        | 0x26AA..=0x26AC
        | 0x26BD..=0x26CD
        | 0x26CF..=0x26E1
        | 0x2700..=0x2704
        | 0x2706..=0x2709
        | 0x270B..=0x271C
        | 0x2722..=0x2727
        | 0x2729..=0x274B
        | 0x274D
        | 0x274F..=0x2752
        | 0x2756..=0x2775
        | 0x2794
        | 0x2798..=0x27AF
        | 0x27B1..=0x27BE
        | 0x2800..=0x28FF
        | 0x2B00..=0x2B0D
        | 0x2B12..=0x2B2F
        | 0x2B4D..=0x2B73
        | 0x2B76..=0x2B95
        | 0x2B97..=0x2BFD
        | 0x2BFF
        | 0x4DC0..=0x4DFF
        | 0xFFF9..=0xFFFB
        | 0x10140..=0x1018E
        | 0x10190..=0x1019C
        | 0x101A0
        | 0x101D0..=0x101FD
        | 0x102E0..=0x102FB
        | 0x10E60..=0x10E7E
        | 0x1D2E0..=0x1D2F3
        | 0x1D300..=0x1D356
        | 0x1D360..=0x1D378
        | 0x1F000..=0x1F02B
        | 0x1F030..=0x1F093
        | 0x1F0A0..=0x1F0AE
        | 0x1F0B1..=0x1F0BF
        | 0x1F0C1..=0x1F0CF
        | 0x1F0D1..=0x1F0F5
        | 0x1F30D..=0x1F30F
        | 0x1F315
        | 0x1F31C
        | 0x1F321..=0x1F32C
        | 0x1F336
        | 0x1F378
        | 0x1F37D
        | 0x1F394..=0x1F39F
        | 0x1F3A7
        | 0x1F3AC..=0x1F3AE
        | 0x1F3C2
        | 0x1F3CB..=0x1F3CE
        | 0x1F3D4..=0x1F3DF
        | 0x1F3ED
        | 0x1F3F1..=0x1F3F3
        | 0x1F3F5..=0x1F3F7
        | 0x1F408
        | 0x1F415
        | 0x1F41F
        | 0x1F426
        | 0x1F43F
        | 0x1F441
        | 0x1F446..=0x1F449
        | 0x1F44C..=0x1F44E
        | 0x1F453
        | 0x1F46A
        | 0x1F47D
        | 0x1F4A3
        | 0x1F4B0
        | 0x1F4B3
        | 0x1F4B9
        | 0x1F4BB
        | 0x1F4BF
        | 0x1F4C8..=0x1F4CB
        | 0x1F4DA
        | 0x1F4DF
        | 0x1F4E4..=0x1F4E6
        | 0x1F4EA..=0x1F4ED
        | 0x1F4F9..=0x1F4FB
        | 0x1F4FD
        | 0x1F4FE
        | 0x1F503
        | 0x1F507..=0x1F50A
        | 0x1F50D
        | 0x1F512
        | 0x1F513
        | 0x1F53E..=0x1F545
        | 0x1F54A
        | 0x1F550..=0x1F579
        | 0x1F57B..=0x1F594
        | 0x1F597..=0x1F5A3
        | 0x1F5A5..=0x1F5FA
        | 0x1F650..=0x1F67F
        | 0x1F687
        | 0x1F68D
        | 0x1F691
        | 0x1F694
        | 0x1F698
        | 0x1F6AD
        | 0x1F6B2
        | 0x1F6B9
        | 0x1F6BA
        | 0x1F6BC
        | 0x1F6C6..=0x1F6CB
        | 0x1F6CD..=0x1F6CF
        | 0x1F6D3..=0x1F6D7
        | 0x1F6E0..=0x1F6EA
        | 0x1F6F0..=0x1F6F3
        | 0x1F6F7..=0x1F6FC
        | 0x1F780..=0x1F7D8
        | 0x1F7E0..=0x1F7EB
        | 0x1F800..=0x1F80B
        | 0x1F810..=0x1F847
        | 0x1F850..=0x1F859
        | 0x1F860..=0x1F887
        | 0x1F890..=0x1F8AD
        | 0x1F8B0..=0x1F8B1
        | 0x1F93B
        | 0x1F946
        | 0x1FA00..=0x1FA53
        | 0x1FA60..=0x1FA6D
        | 0x1FA70..=0x1FA74
        | 0x1FA78..=0x1FA7A
        | 0x1FA80..=0x1FA86
        | 0x1FA90..=0x1FAA8
        | 0x1FAB0..=0x1FAB6
        | 0x1FAC0..=0x1FAC2
        | 0x1FAD0..=0x1FAD6
        | 0x1FB00..=0x1FBCA
        | 0x1FBF0..=0x1FBF9 => HB_SYMBOL_MISC_TWO,

        0x2049
        | 0x2122
        | 0x2139
        | 0x23EA..=0x23EC
        | 0x23F0
        | 0x2705
        | 0x2708..=0x270C
        | 0x2728
        | 0x274C
        | 0x274E
        | 0x2753..=0x2755
        | 0x2795..=0x2797
        | 0x27B0
        | 0x27BF
        | 0x3030
        | 0x303D
        | 0x3297
        | 0x3299
        | 0xFEFF
        | 0x1F191..=0x1F19A
        | 0x1F1E6..=0x1F1FF
        | 0x1F201
        | 0x1F202
        | 0x1F21A
        | 0x1F22F
        | 0x1F232..=0x1F23A
        | 0x1F250
        | 0x1F251
        | 0x1F300..=0x1F320
        | 0x1F330..=0x1F335
        | 0x1F337..=0x1F37C
        | 0x1F380..=0x1F393
        | 0x1F3A0..=0x1F3C4
        | 0x1F3C6..=0x1F3CA
        | 0x1F3E0..=0x1F3F0
        | 0x1F400..=0x1F429
        | 0x1F42B..=0x1F43E
        | 0x1F440
        | 0x1F442..=0x1F4F7
        | 0x1F4F9..=0x1F4FC
        | 0x1F500..=0x1F53D
        | 0x1F5FB..=0x1F640
        | 0x1F645..=0x1F64F
        | 0x1F680..=0x1F697
        | 0x1F699..=0x1F6C5
        | 0xFE4E5..=0xFE4EE
        | 0xFE82C
        | 0xFE82E..=0xFE837 => HB_SYMBOL_EMOJI,

        _ => HB_SCRIPT_UNKNOWN,
    }
}

pub struct FontLibrary(*mut FtLibrary);

pub struct FontOpener(Rc<FontLibrary>);

#[derive(Default)]
pub struct GlyphRenderStats {
    pub cached: usize,
    pub rasterized: usize,
}

const GLYPH_CACHE_BYTES: usize = 512 * 1024;
const GLYPH_CACHE_ENTRIES: usize = 1024;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct GlyphKey {
    codepoint: u32,
    script: Option<HbScript>,
    strength: FtPos,
}

struct GlyphBitmap {
    left: i32,
    top: i32,
    width: usize,
    rows: usize,
    pixels: Vec<u8>,
}

impl GlyphBitmap {
    unsafe fn copy(slot: *mut FtGlyphSlot) -> Option<Self> {
        let bitmap = &(*slot).bitmap;
        let width = usize::try_from(bitmap.width).ok()?;
        let rows = usize::try_from(bitmap.rows).ok()?;
        let len = width.checked_mul(rows)?;
        if len > GLYPH_CACHE_BYTES
            || (bitmap.pitch.unsigned_abs() as usize) < width
            || (len > 0 && bitmap.buffer.is_null())
        {
            return None;
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).ok()?;
        for y in 0..rows {
            for x in 0..width {
                pixels.push(
                    *bitmap
                        .buffer
                        .offset(bitmap.pitch as isize * y as isize + x as isize),
                );
            }
        }
        Some(Self {
            left: (*slot).bitmap_left,
            top: (*slot).bitmap_top,
            width,
            rows,
            pixels,
        })
    }

    fn draw(&self, fb: &mut dyn Framebuffer, color: Color, pos: Point) {
        let top_left = pos + pt!(self.left, -self.top);
        for y in 0..self.rows {
            for x in 0..self.width {
                let alpha = self.pixels[y * self.width + x] as f32 / 255.0;
                let pt = top_left + pt!(x as i32, y as i32);
                fb.set_blended_pixel(pt.x as u32, pt.y as u32, color, alpha);
            }
        }
    }
}

pub struct Font {
    lib: Rc<FontLibrary>,
    face: *mut FtFace,
    font: *mut HbFont,
    size: u32,
    dpi: u16,
    // used as truncation mark
    pub ellipsis: RenderPlan,
    // lowercase and uppercase x heights
    pub x_heights: (u32, u32),
    space_codepoint: u32,
    // Repeated words and punctuation dominate EPUB shaping calls. Keep this
    // per face and size; long strings and custom OpenType features bypass it.
    plan_cache: FxHashMap<String, RenderPlan>,
    // The face's size and variation are fixed between cache clears. Color and
    // position are applied when drawing, so they do not belong in the key.
    glyph_cache: FxHashMap<GlyphKey, GlyphBitmap>,
    glyph_cache_bytes: usize,
}

impl FontOpener {
    pub fn new() -> Result<FontOpener, Error> {
        unsafe {
            let mut lib = ptr::null_mut();
            let ret = FT_Init_FreeType(&mut lib);
            if ret != FT_ERR_OK {
                Err(Error::from(FreetypeError::from(ret)))
            } else {
                Ok(FontOpener(Rc::new(FontLibrary(lib))))
            }
        }
    }

    pub fn open<P: AsRef<Path>>(&self, path: P) -> Result<Font, Error> {
        unsafe {
            let mut face = ptr::null_mut();
            let c_path = CString::new(path.as_ref().as_os_str().as_bytes())?;
            let ret = FT_New_Face((self.0).0, c_path.as_ptr(), 0, &mut face);
            if ret != FT_ERR_OK {
                return Err(Error::from(FreetypeError::from(ret)));
            }
            let font = ptr::null_mut();
            let ellipsis = RenderPlan::default();
            let x_heights = (0, 0);
            let space_codepoint = FT_Get_Char_Index(face, ' ' as libc::c_ulong);
            Ok(Font {
                lib: self.0.clone(),
                face,
                font,
                size: 0,
                dpi: 0,
                ellipsis,
                x_heights,
                space_codepoint,
                plan_cache: FxHashMap::default(),
                glyph_cache: FxHashMap::default(),
                glyph_cache_bytes: 0,
            })
        }
    }
}

impl Font {
    fn clear_glyph_cache(&mut self) {
        self.glyph_cache.clear();
        self.glyph_cache_bytes = 0;
    }

    pub fn family_name(&self) -> Option<&str> {
        unsafe {
            let ptr = (*self.face).family_name;
            if ptr.is_null() {
                return None;
            }
            CStr::from_ptr(ptr).to_str().ok()
        }
    }

    pub fn style_name(&self) -> Option<&str> {
        unsafe {
            let ptr = (*self.face).style_name;
            if ptr.is_null() {
                return None;
            }
            CStr::from_ptr(ptr).to_str().ok()
        }
    }

    pub fn set_size(&mut self, size: u32, dpi: u16) {
        if !self.font.is_null() && self.size == size && self.dpi == dpi {
            return;
        }

        self.size = size;
        self.dpi = dpi;
        self.plan_cache.clear();
        self.clear_glyph_cache();

        unsafe {
            let ret = FT_Set_Char_Size(self.face, size as FtF26Dot6, 0, dpi as libc::c_uint, 0);

            if ret != FT_ERR_OK {
                return;
            }

            if self.font.is_null() {
                self.font = hb_ft_font_create(self.face, ptr::null());
            } else {
                hb_ft_font_changed(self.font);
            }

            self.ellipsis = self.plan("…", None, None);
            self.x_heights = (self.height('x'), self.height('X'));
        }
    }

    pub fn set_variations(&mut self, specs: &[&str]) {
        self.plan_cache.clear();
        self.clear_glyph_cache();
        unsafe {
            let mut varia = ptr::null_mut();
            let ret = FT_Get_MM_Var(self.face, &mut varia);

            if ret != FT_ERR_OK {
                return;
            }

            let axes_count = (*varia).num_axis as usize;
            let mut coords = Vec::with_capacity(axes_count);

            for i in 0..(axes_count as isize) {
                let axis = ((*varia).axis).offset(i);
                coords.push((*axis).def);
            }

            for s in specs {
                let tn = &s.as_bytes()[..4];
                let tag = tag(tn[0], tn[1], tn[2], tn[3]);
                let value: f32 = s[5..].parse().unwrap_or_default();

                for i in 0..(axes_count as isize) {
                    let axis = ((*varia).axis).offset(i);

                    if (*axis).tag == tag as libc::c_ulong {
                        let scaled_value = ((value * 65536.0) as FtFixed)
                            .min((*axis).maximum)
                            .max((*axis).minimum);
                        *coords.get_unchecked_mut(i as usize) = scaled_value;
                        break;
                    }
                }
            }

            let ret = FT_Set_Var_Design_Coordinates(
                self.face,
                coords.len() as libc::c_uint,
                coords.as_ptr(),
            );

            if ret == FT_ERR_OK && !self.font.is_null() {
                hb_ft_font_changed(self.font);
            }

            FT_Done_MM_Var(self.lib.0, varia);
        }
    }

    #[inline]
    unsafe fn patch(
        &mut self,
        txt: &str,
        features: &[HbFeature],
        render_plan: &mut RenderPlan,
        missing_glyphs: Vec<(usize, usize)>,
        buf: *mut HbBuffer,
    ) {
        let mut drift = 0;
        for (mut start, mut end) in missing_glyphs.into_iter() {
            start = (start as i32 + drift).max(0) as usize;
            end = (end as i32 + drift).max(0) as usize;
            hb_buffer_clear_contents(buf);
            let start_index = render_plan.glyphs[start].cluster;
            let end_index = render_plan
                .glyphs
                .get(end)
                .map(|g| g.cluster)
                .unwrap_or_else(|| txt.len());
            let chunk = &txt[start_index..end_index];
            hb_buffer_add_utf8(
                buf,
                chunk.as_ptr() as *const libc::c_char,
                chunk.len() as libc::c_int,
                0,
                -1,
            );
            hb_buffer_guess_segment_properties(buf);
            let mut script = hb_buffer_get_script(buf);
            // Roman numerals are Latin to HarfBuzz, but not in the Latin fonts.
            if matches!(
                script,
                HB_SCRIPT_INVALID | HB_SCRIPT_UNKNOWN | HB_SCRIPT_LATIN
            ) {
                if let Some(c) = chunk.chars().next() {
                    script = script_from_code(u32::from(c));
                }
            }
            let font_data = font_data_from_script(script);
            let mut face = ptr::null_mut();
            FT_New_Memory_Face(
                (self.lib).0,
                font_data.as_ptr() as *const FtByte,
                font_data.len() as libc::c_long,
                0,
                &mut face,
            );
            FT_Set_Pixel_Sizes(face, (*(*self.face).size).metrics.x_ppem as libc::c_uint, 0);
            let font = hb_ft_font_create(face, ptr::null());
            hb_shape(font, buf, features.as_ptr(), features.len() as libc::c_uint);
            let len = hb_buffer_get_length(buf) as usize;
            let info = hb_buffer_get_glyph_infos(buf, ptr::null_mut());
            let pos = hb_buffer_get_glyph_positions(buf, ptr::null_mut());
            let mut glyphs = Vec::with_capacity(len);

            for i in 0..len {
                let pos_i = &*pos.add(i);
                let info_i = &*info.add(i);
                render_plan.width += pos_i.x_advance >> 6;
                glyphs.push(GlyphPlan {
                    codepoint: info_i.codepoint,
                    cluster: start_index + info_i.cluster as usize,
                    advance: pt!(pos_i.x_advance >> 6, pos_i.y_advance >> 6),
                    offset: pt!(pos_i.x_offset >> 6, -pos_i.y_offset >> 6),
                });
                render_plan.scripts.insert(start + i, script);
            }

            render_plan.glyphs.splice(start..end, glyphs.into_iter());
            drift += len as i32 - (end - start) as i32;

            hb_font_destroy(font);
            FT_Done_Face(face);
        }
    }

    pub fn plan<S: AsRef<str>>(
        &mut self,
        text: S,
        max_width: Option<i32>,
        features: Option<&[String]>,
    ) -> RenderPlan {
        let text = text.as_ref();
        let cacheable = max_width.is_none() && features.is_none() && text.len() <= 48;
        if cacheable {
            if let Some(plan) = self.plan_cache.get(text) {
                return plan.clone();
            }
        }
        unsafe {
            let buf = hb_buffer_create();
            hb_buffer_add_utf8(
                buf,
                text.as_ptr() as *const libc::c_char,
                text.len() as libc::c_int,
                0,
                -1,
            );

            // If the direction is RTL, the clusters are given in reverse order.
            hb_buffer_set_direction(buf, HB_DIRECTION_LTR);
            hb_buffer_guess_segment_properties(buf);

            let features_vec: Vec<HbFeature> = features
                .map(|ftr| {
                    ftr.iter()
                        .filter_map(|f| {
                            let mut feature = HbFeature::default();
                            let ret = hb_feature_from_string(
                                f.as_ptr() as *const libc::c_char,
                                f.len() as libc::c_int,
                                &mut feature,
                            );
                            if ret == 1 {
                                Some(feature)
                            } else {
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();

            hb_shape(
                self.font,
                buf,
                features_vec.as_ptr(),
                features_vec.len() as libc::c_uint,
            );

            let len = hb_buffer_get_length(buf) as usize;
            let info = hb_buffer_get_glyph_infos(buf, ptr::null_mut());
            let pos = hb_buffer_get_glyph_positions(buf, ptr::null_mut());
            let mut render_plan = RenderPlan::default();
            let mut missing_glyphs = Vec::new();

            for i in 0..len {
                let pos_i = &*pos.add(i);
                let info_i = &*info.add(i);
                if info_i.codepoint == 0 {
                    if let Some((start, end)) = missing_glyphs.pop() {
                        if i == end {
                            missing_glyphs.push((start, end + 1));
                        } else {
                            missing_glyphs.push((start, end));
                            missing_glyphs.push((i, i + 1));
                        }
                    } else {
                        missing_glyphs.push((i, i + 1));
                    }
                } else {
                    render_plan.width += pos_i.x_advance >> 6;
                }
                let glyph = GlyphPlan {
                    codepoint: info_i.codepoint,
                    cluster: info_i.cluster as usize,
                    advance: pt!(pos_i.x_advance >> 6, pos_i.y_advance >> 6),
                    offset: pt!(pos_i.x_offset >> 6, -pos_i.y_offset >> 6),
                };
                render_plan.glyphs.push(glyph);
            }

            self.patch(text, &features_vec, &mut render_plan, missing_glyphs, buf);

            hb_buffer_destroy(buf);

            if let Some(mw) = max_width {
                self.crop_right(&mut render_plan, mw);
            }

            if cacheable {
                // Bound the cache even for books with many distinct names or
                // words. Clearing keeps lookup and memory behavior predictable.
                if self.plan_cache.len() >= 2048 {
                    self.plan_cache.clear();
                }
                self.plan_cache
                    .insert(text.to_string(), render_plan.clone());
            }
            render_plan
        }
    }

    #[inline]
    pub fn crop_right(&self, render_plan: &mut RenderPlan, max_width: i32) {
        if render_plan.width <= max_width {
            return;
        }

        render_plan.width += self.ellipsis.width;

        while let Some(gp) = render_plan.glyphs.pop() {
            render_plan.width -= gp.advance.x;
            if render_plan.width <= max_width {
                break;
            }
        }

        let len = render_plan.glyphs.len();
        render_plan.scripts.retain(|&k, _| k < len);
        render_plan
            .glyphs
            .extend_from_slice(&self.ellipsis.glyphs[..]);
    }

    #[inline]
    pub fn trim_left(&self, render_plan: &mut RenderPlan) {
        if render_plan.glyphs.is_empty() {
            return;
        }

        let mut i = 0;

        while render_plan.glyphs[i].codepoint == self.space_codepoint {
            render_plan.width -= render_plan.glyphs[i].advance.x;
            i += 1;
        }

        render_plan.glyphs.drain(..i);
        render_plan.scripts = render_plan
            .scripts
            .iter()
            .filter_map(|(&k, &v)| if k < i { None } else { Some((k - i, v)) })
            .collect();
    }

    #[inline]
    pub fn crop_around(&self, render_plan: &mut RenderPlan, index: usize, max_width: i32) -> usize {
        if render_plan.width <= max_width {
            return 0;
        }

        let len = render_plan.glyphs.len();
        let mut width = 0;
        let mut polarity = 0;
        let mut upper_index = index;
        let mut lower_index = index as i32 - 1;

        loop {
            let next_width;
            if upper_index < len && (polarity % 2 == 0 || lower_index < 0) {
                next_width = width + render_plan.glyphs[upper_index].advance.x;
                if next_width > max_width {
                    break;
                } else {
                    width = next_width;
                }
                upper_index += 1;
            } else if lower_index >= 0 && (polarity % 2 == 1 || upper_index == len) {
                next_width = width + render_plan.glyphs[lower_index as usize].advance.x;
                if next_width > max_width {
                    break;
                } else {
                    width = next_width;
                }
                lower_index -= 1;
            }
            polarity += 1;
        }

        if upper_index < len {
            width += self.ellipsis.width;
            upper_index -= 1;
            while width > max_width && upper_index > (lower_index.max(0) as usize) {
                width -= render_plan.glyphs[upper_index].advance.x;
                upper_index -= 1;
            }
            render_plan.glyphs.truncate(upper_index + 1);
            render_plan
                .glyphs
                .extend_from_slice(&self.ellipsis.glyphs[..]);
        }

        if lower_index >= 0 {
            width += self.ellipsis.width;
            lower_index += 1;
            while width > max_width && (lower_index as usize) < upper_index {
                width -= render_plan.glyphs[lower_index as usize].advance.x;
                lower_index += 1;
            }
            render_plan.glyphs = self
                .ellipsis
                .glyphs
                .iter()
                .chain(render_plan.glyphs[lower_index as usize..].iter())
                .cloned()
                .collect();
        }

        render_plan
            .scripts
            .retain(|&k, _| k >= lower_index.max(0) as usize && k <= upper_index);
        if lower_index > 0 {
            render_plan.scripts = render_plan
                .scripts
                .drain()
                .map(|(k, v)| (k - lower_index as usize + 1, v))
                .collect();
        }
        render_plan.width = width;

        if lower_index < 0 {
            0
        } else {
            lower_index as usize
        }
    }

    pub fn cut_point(&self, render_plan: &RenderPlan, max_width: i32) -> (usize, i32) {
        let mut width = render_plan.width;
        let glyphs = &render_plan.glyphs;
        let mut i = glyphs.len() - 1;

        width -= glyphs[i].advance.x;

        while i > 0 && width > max_width {
            i -= 1;
            width -= glyphs[i].advance.x;
        }

        let j = i;
        let last_width = width;

        while i > 0 && glyphs[i].codepoint != self.space_codepoint {
            i -= 1;
            width -= glyphs[i].advance.x;
        }

        if i == 0 {
            i = j;
            width = last_width;
        }

        (i, width)
    }

    pub fn render(
        &mut self,
        fb: &mut dyn Framebuffer,
        color: Color,
        render_plan: &RenderPlan,
        origin: Point,
    ) {
        self.render_with_weight(fb, color, render_plan, origin, 0.0);
    }

    /// Adjust outline thickness in output pixels without changing shaped advances.
    pub fn render_with_weight(
        &mut self,
        fb: &mut dyn Framebuffer,
        color: Color,
        render_plan: &RenderPlan,
        origin: Point,
        weight: f32,
    ) -> GlyphRenderStats {
        let strength = (weight * 64.0).round() as FtPos;
        let mut stats = GlyphRenderStats::default();
        unsafe {
            let mut pos = origin;
            let mut fallback_faces = FxHashMap::default();

            for (index, glyph) in render_plan.glyphs.iter().enumerate() {
                let key = GlyphKey {
                    codepoint: glyph.codepoint,
                    script: render_plan.scripts.get(&index).copied(),
                    strength,
                };
                if let Some(bitmap) = self.glyph_cache.get(&key) {
                    stats.cached += 1;
                    bitmap.draw(fb, color, pos + glyph.offset);
                    pos += glyph.advance;
                    continue;
                }

                let face = if let Some(script) = render_plan.scripts.get(&index) {
                    *fallback_faces.entry(script).or_insert_with(|| {
                        let font_data = font_data_from_script(*script);
                        let mut face = ptr::null_mut();
                        FT_New_Memory_Face(
                            (self.lib).0,
                            font_data.as_ptr() as *const FtByte,
                            font_data.len() as libc::c_long,
                            0,
                            &mut face,
                        );
                        FT_Set_Pixel_Sizes(
                            face,
                            (*(*self.face).size).metrics.x_ppem as libc::c_uint,
                            0,
                        );
                        face
                    })
                } else {
                    self.face
                };

                stats.rasterized += 1;
                let flags = if strength == 0 {
                    FT_LOAD_RENDER | FT_LOAD_NO_HINTING
                } else {
                    FT_LOAD_NO_HINTING
                };
                if FT_Load_Glyph(face, glyph.codepoint, flags) != FT_ERR_OK {
                    pos += glyph.advance;
                    continue;
                }

                let glyph_slot = (*face).glyph;
                if strength != 0 {
                    if (*glyph_slot).format == FT_GLYPH_FORMAT_OUTLINE {
                        let outline = &mut (*glyph_slot).outline;
                        if FT_Outline_EmboldenXY(outline, strength, strength) == FT_ERR_OK {
                            FT_Outline_Translate(outline, -strength / 2, -strength / 2);
                        }
                    }
                    if FT_Render_Glyph(glyph_slot, FT_RENDER_MODE_NORMAL) != FT_ERR_OK {
                        pos += glyph.advance;
                        continue;
                    }
                }
                let top_left =
                    pos + glyph.offset + pt!((*glyph_slot).bitmap_left, -(*glyph_slot).bitmap_top);
                let bitmap = &(*glyph_slot).bitmap;

                for y in 0..bitmap.rows {
                    for x in 0..bitmap.width {
                        let blackness = *bitmap.buffer.offset((bitmap.pitch * y + x) as isize);
                        let alpha = blackness as f32 / 255.0;
                        let pt = top_left + pt!(x, y);
                        fb.set_blended_pixel(pt.x as u32, pt.y as u32, color, alpha);
                    }
                }

                if let Some(cached) = GlyphBitmap::copy(glyph_slot) {
                    let bytes = cached.pixels.len();
                    if self.glyph_cache.len() >= GLYPH_CACHE_ENTRIES
                        || self.glyph_cache_bytes + bytes > GLYPH_CACHE_BYTES
                    {
                        self.clear_glyph_cache();
                    }
                    self.glyph_cache_bytes += bytes;
                    self.glyph_cache.insert(key, cached);
                }

                pos += glyph.advance;
            }

            for (_, face) in fallback_faces {
                FT_Done_Face(face);
            }
        }
        stats
    }

    pub fn height(&self, c: char) -> u32 {
        unsafe {
            FT_Load_Char(self.face, c as libc::c_ulong, FT_LOAD_DEFAULT);
            let metrics = &((*(*self.face).glyph).metrics);
            (metrics.height >> 6) as u32
        }
    }

    pub fn em(&self) -> u16 {
        unsafe { (*(*self.face).size).metrics.x_ppem as u16 }
    }

    pub fn ascender(&self) -> i32 {
        unsafe { (*(*self.face).size).metrics.ascender as i32 / 64 }
    }

    pub fn descender(&self) -> i32 {
        unsafe { (*(*self.face).size).metrics.descender as i32 / 64 }
    }

    /// Where the underline sits below the baseline and how thick it is, in pixels at the size set.
    pub fn underline_metrics(&self) -> (i32, i32) {
        unsafe {
            let face = &*self.face;
            let em = (*face.size).metrics.y_ppem as f32;
            let units = face.units_per_em as f32;
            let px = |value: i16, fallback: f32| {
                if value == 0 || units == 0.0 {
                    (em * fallback).round() as i32
                } else {
                    (value as f32 * em / units).round() as i32
                }
            };
            (
                px(-face.underline_position, 0.1),
                px(face.underline_thickness, 0.05),
            )
        }
    }

    pub fn line_height(&self) -> i32 {
        unsafe { (*(*self.face).size).metrics.height as i32 / 64 }
    }
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
struct GlyphPlan {
    codepoint: u32,
    cluster: usize,
    offset: Point,
    advance: Point,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderPlan {
    pub width: i32,
    scripts: FxHashMap<usize, HbScript>,
    glyphs: Vec<GlyphPlan>,
}

impl RenderPlan {
    /// The byte offset in the shaped text and the width of each glyph cluster, in text order.
    pub fn cluster_widths(&self) -> Vec<(usize, i32)> {
        let mut widths = BTreeMap::new();
        for glyph in &self.glyphs {
            *widths.entry(glyph.cluster).or_insert(0) += glyph.advance.x;
        }
        widths.into_iter().collect()
    }
}

impl Default for RenderPlan {
    fn default() -> RenderPlan {
        RenderPlan {
            width: 0,
            scripts: FxHashMap::default(),
            glyphs: Vec::new(),
        }
    }
}

impl RenderPlan {
    pub fn scale(&self, scale: f32) -> RenderPlan {
        let width = (scale * self.width as f32) as i32;
        let scripts = self.scripts.clone();
        let glyphs = self
            .glyphs
            .iter()
            .map(|gp| GlyphPlan {
                offset: Point::from(scale * Vec2::from(gp.offset)),
                advance: Point::from(scale * Vec2::from(gp.advance)),
                ..*gp
            })
            .collect();
        RenderPlan {
            width,
            scripts,
            glyphs,
        }
    }

    pub fn space_out(&mut self, letter_spacing: i32) {
        if letter_spacing == 0 {
            return;
        }

        if let Some((_, start)) = self.glyphs.split_last_mut() {
            let len = start.len() as i32;
            for glyph in start {
                glyph.advance.x += letter_spacing;
            }
            self.width += len * letter_spacing;
        }
    }

    pub fn split_off(&mut self, index: usize, width: i32) -> RenderPlan {
        let mut next_scripts = FxHashMap::default();
        if !self.scripts.is_empty() {
            for i in index..self.glyphs.len() {
                self.scripts
                    .remove_entry(&i)
                    .map(|(k, v)| next_scripts.insert(k - index, v));
            }
        }
        let next_glyphs = self.glyphs.split_off(index);
        let next_width = self.width - width;
        self.width = width;
        RenderPlan {
            width: next_width,
            scripts: next_scripts,
            glyphs: next_glyphs,
        }
    }

    pub fn index_from_advance(&self, advance: i32) -> usize {
        let mut sum = 0;
        let mut index = 0;
        while index < self.glyphs.len() {
            let gad = self.glyph_advance(index);
            sum += gad;
            if sum > advance {
                if sum - advance < advance - sum + gad {
                    index += 1;
                }
                break;
            }
            index += 1;
        }
        index
    }

    pub fn append(&mut self, other: &mut Self) {
        let next_index = self.glyphs.len();
        self.scripts
            .extend(other.scripts.iter().map(|(k, v)| (next_index + k, *v)));
        self.glyphs.append(&mut other.glyphs);
        self.width += other.width;
    }

    pub fn total_advance(&self, index: usize) -> i32 {
        self.glyphs.iter().take(index).map(|g| g.advance.x).sum()
    }

    #[inline]
    pub fn glyph_advance(&self, index: usize) -> i32 {
        self.glyphs[index].advance.x
    }
}

impl Drop for FontLibrary {
    fn drop(&mut self) {
        unsafe {
            FT_Done_FreeType(self.0);
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            FT_Done_Face(self.face);
            if !self.font.is_null() {
                hb_font_destroy(self.font);
            }
        }
    }
}

#[cfg(test)]
mod glyph_cache_tests {
    use super::*;
    use crate::framebuffer::Pixmap;

    #[test]
    fn cached_glyphs_match_first_render_and_reset_for_size_and_weight() {
        let opener = FontOpener::new().unwrap();
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/LibertinusSerif-Regular.otf");
        let mut font = opener.open(path).unwrap();
        for size in [900, 1100] {
            font.set_size(size, 300);
            assert!(font.glyph_cache.is_empty());
            let plan = font.plan("office fi office ffi — 123", None, None);
            for weight in [0.0, 0.75, -0.5] {
                let mut first = Pixmap::new(900, 160, 1);
                let mut second = Pixmap::new(900, 160, 1);
                let first_stats =
                    font.render_with_weight(&mut first, Color::Gray(0), &plan, pt!(20, 90), weight);
                let second_stats = font.render_with_weight(
                    &mut second,
                    Color::Gray(0),
                    &plan,
                    pt!(20, 90),
                    weight,
                );
                assert!(first_stats.rasterized > 0);
                assert_eq!(second_stats.rasterized, 0);
                assert!(second_stats.cached > 0);
                assert_eq!(first.data, second.data);
            }
            let fallback = font.plan("سلام 😀", None, None);
            let mut first = Pixmap::new(900, 160, 1);
            let mut second = Pixmap::new(900, 160, 1);
            font.render_with_weight(&mut first, Color::Gray(0), &fallback, pt!(20, 90), 0.0);
            let stats =
                font.render_with_weight(&mut second, Color::Gray(0), &fallback, pt!(20, 90), 0.0);
            assert!(stats.cached > 0);
            assert_eq!(first.data, second.data);
        }
    }
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    #[test]
    fn box_drawing_blocks_and_roman_numerals_have_a_glyph() {
        let opener = FontOpener::new().unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/NotoSerif-Regular.ttf");
        let mut font = opener.open(path).unwrap();
        font.set_size(900, 300);
        let ranges = ('\u{2160}'..='\u{217f}').chain('\u{2500}'..='\u{259f}');
        let missing: String = ranges
            .filter(|c| {
                let plan = font.plan(format!("a {c} b"), None, None);
                plan.glyphs.iter().any(|glyph| glyph.codepoint == 0)
            })
            .collect();
        assert_eq!(missing, "");
    }
}

#[cfg(test)]
mod plan_cache_tests {
    use super::*;

    #[test]
    fn cached_plans_match_fresh_shaping_and_size_changes() {
        let opener = FontOpener::new().unwrap();
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/LibertinusSerif-Regular.otf");
        let mut font = opener.open(path).unwrap();
        for size in [900, 1200] {
            font.set_size(size, 300);
            for word in ["chapter", "chapter", "résumé", "—", "office"] {
                let cached = font.plan(word, None, None);
                font.plan_cache.clear();
                let fresh = font.plan(word, None, None);
                assert_eq!(format!("{cached:?}"), format!("{fresh:?}"));
            }
        }
    }
}

#[inline]
fn tag(c1: u8, c2: u8, c3: u8, c4: u8) -> u32 {
    ((c1 as u32) << 24) | ((c2 as u32) << 16) | ((c3 as u32) << 8) | c4 as u32
}

#[derive(Error, Debug)]
enum FreetypeError {
    #[error("Unknown error with code {0}.")]
    UnknownError(FtError),

    #[error("Cannot open resource.")]
    CannotOpenResource,

    #[error("Unknown file format.")]
    UnknownFileFormat,

    #[error("Broken file.")]
    InvalidFileFormat,

    #[error("Invalid FreeType version.")]
    InvalidVersion,

    #[error("Module version is too low.")]
    LowerModuleVersion,

    #[error("Invalid argument.")]
    InvalidArgument,

    #[error("Unimplemented feature.")]
    UnimplementedFeature,

    #[error("Broken table.")]
    InvalidTable,

    #[error("Broken offset within table.")]
    InvalidOffset,

    #[error("Array allocation size too large.")]
    ArrayTooLarge,

    #[error("Missing module.")]
    MissingModule,

    #[error("Missing property.")]
    MissingProperty,

    #[error("Invalid glyph index.")]
    InvalidGlyphIndex,

    #[error("Invalid character code.")]
    InvalidCharacterCode,

    #[error("Unsupported glyph image format.")]
    InvalidGlyphFormat,

    #[error("Cannot render this glyph format.")]
    CannotRenderGlyph,

    #[error("Invalid outline.")]
    InvalidOutline,

    #[error("Invalid composite glyph.")]
    InvalidComposite,

    #[error("Too many hints.")]
    TooManyHints,

    #[error("Invalid pixel size.")]
    InvalidPixelSize,

    #[error("Invalid object handle.")]
    InvalidHandle,

    #[error("Invalid library handle.")]
    InvalidLibraryHandle,

    #[error("Invalid module handle.")]
    InvalidDriverHandle,

    #[error("Invalid face handle.")]
    InvalidFaceHandle,

    #[error("Invalid size handle.")]
    InvalidSizeHandle,

    #[error("Invalid glyph slot handle.")]
    InvalidSlotHandle,

    #[error("Invalid charmap handle.")]
    InvalidCharMapHandle,

    #[error("Invalid cache manager handle.")]
    InvalidCacheHandle,

    #[error("Invalid stream handle.")]
    InvalidStreamHandle,

    #[error("Too many modules.")]
    TooManyDrivers,

    #[error("Too many extensions.")]
    TooManyExtensions,

    #[error("Out of memory.")]
    OutOfMemory,

    #[error("Unlisted object.")]
    UnlistedObject,

    #[error("Cannot open stream.")]
    CannotOpenStream,

    #[error("Invalid stream seek.")]
    InvalidStreamSeek,

    #[error("Invalid stream skip.")]
    InvalidStreamSkip,

    #[error("Invalid stream read.")]
    InvalidStreamRead,

    #[error("Invalid stream operation.")]
    InvalidStreamOperation,

    #[error("Invalid frame operation.")]
    InvalidFrameOperation,

    #[error("Nested frame access.")]
    NestedFrameAccess,

    #[error("Invalid frame read.")]
    InvalidFrameRead,

    #[error("Raster uninitialized.")]
    RasterUninitialized,

    #[error("Raster corrupted.")]
    RasterCorrupted,

    #[error("Raster overflow.")]
    RasterOverflow,

    #[error("Negative height while rastering.")]
    RasterNegativeHeight,

    #[error("Too many registered caches.")]
    TooManyCaches,

    #[error("Invalid opcode.")]
    InvalidOpcode,

    #[error("Too few arguments.")]
    TooFewArguments,

    #[error("Stack overflow.")]
    StackOverflow,

    #[error("Code overflow.")]
    CodeOverflow,

    #[error("Bad argument.")]
    BadArgument,

    #[error("Division by zero.")]
    DivideByZero,

    #[error("Invalid reference.")]
    InvalidReference,

    #[error("Found debug opcode.")]
    DebugOpCode,

    #[error("Found ENDF opcode in execution stream.")]
    ENDFInExecStream,

    #[error("Nested DEFS.")]
    NestedDEFS,

    #[error("Invalid code range.")]
    InvalidCodeRange,

    #[error("Execution context too long.")]
    ExecutionTooLong,

    #[error("Too many function definitions.")]
    TooManyFunctionDefs,

    #[error("Too many instruction definitions.")]
    TooManyInstructionDefs,

    #[error("SFNT font table missing.")]
    TableMissing,

    #[error("Horizontal header (hhea) table missing.")]
    HorizHeaderMissing,

    #[error("Locations (loca) table missing.")]
    LocationsMissing,

    #[error("Name table missing.")]
    NameTableMissing,

    #[error("Character map (cmap) table missing.")]
    CMapTableMissing,

    #[error("Horizontal metrics (hmtx) table missing.")]
    HmtxTableMissing,

    #[error("PostScript (post) table missing.")]
    PostTableMissing,

    #[error("Invalid horizontal metrics.")]
    InvalidHorizMetrics,

    #[error("Invalid character map (cmap) format.")]
    InvalidCharMapFormat,

    #[error("Invalid ppem value.")]
    InvalidPPem,

    #[error("Invalid vertical metrics.")]
    InvalidVertMetrics,

    #[error("Could not find context.")]
    CouldNotFindContext,

    #[error("Invalid PostScript (post) table format.")]
    InvalidPostTableFormat,

    #[error("Invalid PostScript (post) table.")]
    InvalidPostTable,

    #[error("Found FDEF or IDEF opcode in glyf bytecode.")]
    DEFInGlyfBytecode,

    #[error("Missing bitmap in strike.")]
    MissingBitmap,

    #[error("Opcode syntax error.")]
    SyntaxError,

    #[error("Argument stack underflow.")]
    StackUnderflow,

    #[error("Ignore.")]
    Ignore,

    #[error("No Unicode glyph name found.")]
    NoUnicodeGlyphName,

    #[error("Glyph too big for hinting.")]
    GlyphTooBig,

    #[error("`STARTFONT' field missing.")]
    MissingStartfontField,

    #[error("`FONT' field missing.")]
    MissingFontField,

    #[error("`SIZE' field missing.")]
    MissingSizeField,

    #[error("`FONTBOUNDINGBOX' field missing.")]
    MissingFontboundingboxField,

    #[error("`CHARS' field missing.")]
    MissingCharsField,

    #[error("`STARTCHAR' field missing.")]
    MissingStartcharField,

    #[error("`ENCODING' field missing.")]
    MissingEncodingField,

    #[error("`BBX' field missing.")]
    MissingBbxField,

    #[error("`BBX' too big.")]
    BbxTooBig,

    #[error("Font header corrupted or missing fields.")]
    CorruptedFontHeader,

    #[error("Font glyphs corrupted or missing fields.")]
    CorruptedFontGlyphs,
}

impl From<FtError> for FreetypeError {
    fn from(code: FtError) -> FreetypeError {
        match code {
            0x01 => FreetypeError::CannotOpenResource,
            0x02 => FreetypeError::UnknownFileFormat,
            0x03 => FreetypeError::InvalidFileFormat,
            0x04 => FreetypeError::InvalidVersion,
            0x05 => FreetypeError::LowerModuleVersion,
            0x06 => FreetypeError::InvalidArgument,
            0x07 => FreetypeError::UnimplementedFeature,
            0x08 => FreetypeError::InvalidTable,
            0x09 => FreetypeError::InvalidOffset,
            0x0A => FreetypeError::ArrayTooLarge,
            0x0B => FreetypeError::MissingModule,
            0x0C => FreetypeError::MissingProperty,
            0x10 => FreetypeError::InvalidGlyphIndex,
            0x11 => FreetypeError::InvalidCharacterCode,
            0x12 => FreetypeError::InvalidGlyphFormat,
            0x13 => FreetypeError::CannotRenderGlyph,
            0x14 => FreetypeError::InvalidOutline,
            0x15 => FreetypeError::InvalidComposite,
            0x16 => FreetypeError::TooManyHints,
            0x17 => FreetypeError::InvalidPixelSize,
            0x20 => FreetypeError::InvalidHandle,
            0x21 => FreetypeError::InvalidLibraryHandle,
            0x22 => FreetypeError::InvalidDriverHandle,
            0x23 => FreetypeError::InvalidFaceHandle,
            0x24 => FreetypeError::InvalidSizeHandle,
            0x25 => FreetypeError::InvalidSlotHandle,
            0x26 => FreetypeError::InvalidCharMapHandle,
            0x27 => FreetypeError::InvalidCacheHandle,
            0x28 => FreetypeError::InvalidStreamHandle,
            0x30 => FreetypeError::TooManyDrivers,
            0x31 => FreetypeError::TooManyExtensions,
            0x40 => FreetypeError::OutOfMemory,
            0x41 => FreetypeError::UnlistedObject,
            0x51 => FreetypeError::CannotOpenStream,
            0x52 => FreetypeError::InvalidStreamSeek,
            0x53 => FreetypeError::InvalidStreamSkip,
            0x54 => FreetypeError::InvalidStreamRead,
            0x55 => FreetypeError::InvalidStreamOperation,
            0x56 => FreetypeError::InvalidFrameOperation,
            0x57 => FreetypeError::NestedFrameAccess,
            0x58 => FreetypeError::InvalidFrameRead,
            0x60 => FreetypeError::RasterUninitialized,
            0x61 => FreetypeError::RasterCorrupted,
            0x62 => FreetypeError::RasterOverflow,
            0x63 => FreetypeError::RasterNegativeHeight,
            0x70 => FreetypeError::TooManyCaches,
            0x80 => FreetypeError::InvalidOpcode,
            0x81 => FreetypeError::TooFewArguments,
            0x82 => FreetypeError::StackOverflow,
            0x83 => FreetypeError::CodeOverflow,
            0x84 => FreetypeError::BadArgument,
            0x85 => FreetypeError::DivideByZero,
            0x86 => FreetypeError::InvalidReference,
            0x87 => FreetypeError::DebugOpCode,
            0x88 => FreetypeError::ENDFInExecStream,
            0x89 => FreetypeError::NestedDEFS,
            0x8A => FreetypeError::InvalidCodeRange,
            0x8B => FreetypeError::ExecutionTooLong,
            0x8C => FreetypeError::TooManyFunctionDefs,
            0x8D => FreetypeError::TooManyInstructionDefs,
            0x8E => FreetypeError::TableMissing,
            0x8F => FreetypeError::HorizHeaderMissing,
            0x90 => FreetypeError::LocationsMissing,
            0x91 => FreetypeError::NameTableMissing,
            0x92 => FreetypeError::CMapTableMissing,
            0x93 => FreetypeError::HmtxTableMissing,
            0x94 => FreetypeError::PostTableMissing,
            0x95 => FreetypeError::InvalidHorizMetrics,
            0x96 => FreetypeError::InvalidCharMapFormat,
            0x97 => FreetypeError::InvalidPPem,
            0x98 => FreetypeError::InvalidVertMetrics,
            0x99 => FreetypeError::CouldNotFindContext,
            0x9A => FreetypeError::InvalidPostTableFormat,
            0x9B => FreetypeError::InvalidPostTable,
            0x9C => FreetypeError::DEFInGlyfBytecode,
            0x9D => FreetypeError::MissingBitmap,
            0xA0 => FreetypeError::SyntaxError,
            0xA1 => FreetypeError::StackUnderflow,
            0xA2 => FreetypeError::Ignore,
            0xA3 => FreetypeError::NoUnicodeGlyphName,
            0xA4 => FreetypeError::GlyphTooBig,
            0xB0 => FreetypeError::MissingStartfontField,
            0xB1 => FreetypeError::MissingFontField,
            0xB2 => FreetypeError::MissingSizeField,
            0xB3 => FreetypeError::MissingFontboundingboxField,
            0xB4 => FreetypeError::MissingCharsField,
            0xB5 => FreetypeError::MissingStartcharField,
            0xB6 => FreetypeError::MissingEncodingField,
            0xB7 => FreetypeError::MissingBbxField,
            0xB8 => FreetypeError::BbxTooBig,
            0xB9 => FreetypeError::CorruptedFontHeader,
            0xBA => FreetypeError::CorruptedFontGlyphs,
            _ => FreetypeError::UnknownError(code),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_hub::test_support::TempDir;
    use std::fs;

    #[test]
    fn fonts_of_the_kobo_software_are_ignored() {
        let dir = std::env::temp_dir().join(format!("plato-kobo-fonts-{}", std::process::id()));
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts");
        for (font, folder) in [
            ("Delius-Regular.ttf", ""),
            ("Cormorant-Regular.ttf", "mine"),
            ("VarelaRound-Regular.ttf", "kobo"),
            ("Parisienne-Regular.ttf", "mine/kobo"),
        ] {
            let folder = dir.join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::copy(fonts.join(font), folder.join(font)).unwrap();
        }
        let names = family_names(&dir).unwrap();
        assert_eq!(
            names.iter().map(String::as_str).collect::<Vec<_>>(),
            ["Cormorant", "Delius", "Parisienne"]
        );
        assert!(FontFamily::from_name("Delius", &dir).is_ok());
        assert!(FontFamily::from_name("Varela Round", &dir).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_lowercase_ttf_and_otf_files_are_fonts() {
        let dir = TempDir::new("font-extensions");
        fs::create_dir(dir.join("sub")).unwrap();
        for name in [
            "a.ttf",
            "sub/b.otf",
            "c.TTF",
            "d.Otf",
            "e.woff",
            "f.ttf.bak",
            "ttf",
            ".g.ttf",
        ] {
            fs::write(dir.join(name), "").unwrap();
        }
        let mut paths = font_paths(&dir).unwrap();
        paths.sort();
        assert_eq!(paths, [dir.join("a.ttf"), dir.join("sub/b.otf")]);
    }
}
