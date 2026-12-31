use crate::metadata::TextAlign;
use crate::settings::ReaderSettings;

const MIN_LINE_HEIGHT: f32 = 1.0;
const MAX_LINE_HEIGHT: f32 = 2.5;
const MAX_FONT_WEIGHT: f32 = 3.0;
const EPSILON: f32 = 1e-3;

/// One of the `[reader]` settings that shape the pages of a book.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutSetting {
    FontSize(f32),
    LineHeight(f32),
    MarginWidth(i32),
    FontWeight(f32),
    FontFamily(String),
    TextAlign(TextAlign),
    /// « Oui » applies all of the book's CSS: the opposite of `ignore-document-css`.
    BookStyle(bool),
}

pub fn book_style_text(settings: &ReaderSettings) -> &'static str {
    if settings.ignore_document_css {
        "Non"
    } else {
        "Oui"
    }
}

pub fn toggled_book_style(settings: &ReaderSettings) -> LayoutSetting {
    LayoutSetting::BookStyle(settings.ignore_document_css)
}

/// The settings changed one step at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stepper {
    FontSize,
    LineHeight,
    MarginWidth,
    FontWeight,
}

impl Stepper {
    /// The neighbouring multiple of the step above or below the current value; `None` at the
    /// bound.
    pub fn next(self, up: bool, settings: &ReaderSettings) -> Option<LayoutSetting> {
        let (value, min, max) = self.range(settings);
        if (up && value >= max - EPSILON) || (!up && value <= min + EPSILON) {
            return None;
        }
        // Counted in steps: adding the step over and over would drift.
        let per_unit = match self {
            Stepper::FontSize | Stepper::FontWeight => 2.0,
            Stepper::LineHeight => 10.0,
            Stepper::MarginWidth => 1.0,
        };
        let steps = value * per_unit;
        let steps = if up {
            (steps + EPSILON).floor() + 1.0
        } else {
            (steps - EPSILON).ceil() - 1.0
        };
        Some(self.setting((steps / per_unit).clamp(min, max)))
    }

    /// The current value and its bounds.
    fn range(self, settings: &ReaderSettings) -> (f32, f32, f32) {
        match self {
            Stepper::FontSize => (
                settings.font_size,
                settings.min_font_size,
                settings.max_font_size,
            ),
            Stepper::LineHeight => (settings.line_height, MIN_LINE_HEIGHT, MAX_LINE_HEIGHT),
            Stepper::MarginWidth => (
                settings.margin_width as f32,
                settings.min_margin_width as f32,
                settings.max_margin_width as f32,
            ),
            Stepper::FontWeight => (settings.font_weight, -MAX_FONT_WEIGHT, MAX_FONT_WEIGHT),
        }
    }

    fn setting(self, value: f32) -> LayoutSetting {
        match self {
            Stepper::FontSize => LayoutSetting::FontSize(value),
            Stepper::LineHeight => LayoutSetting::LineHeight(value),
            Stepper::MarginWidth => LayoutSetting::MarginWidth(value.round() as i32),
            Stepper::FontWeight => LayoutSetting::FontWeight(value),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Stepper::FontSize => "Taille",
            Stepper::LineHeight => "Interligne",
            Stepper::MarginWidth => "Marges",
            Stepper::FontWeight => "Graisse",
        }
    }

    /// The setting a typed value asks for.
    pub fn parse(self, text: &str, settings: &ReaderSettings) -> Option<LayoutSetting> {
        let text = text.trim().replace(',', ".").replace('\u{2212}', "-");
        let value = text.parse::<f32>().ok().filter(|value| value.is_finite())?;
        let (_, min, max) = self.range(settings);
        Some(self.setting(value.clamp(min, max)))
    }

    /// The current value, as shown in French.
    pub fn text(self, settings: &ReaderSettings) -> String {
        match self {
            Stepper::FontSize => number(settings.font_size),
            Stepper::LineHeight => number(settings.line_height),
            Stepper::MarginWidth => format!("{} mm", settings.margin_width),
            Stepper::FontWeight => {
                let shown = number(settings.font_weight);
                if settings.font_weight > 0.0 && shown != "0" {
                    format!("+{shown}")
                } else {
                    shown
                }
            }
        }
    }
}

/// At most two decimals, none useless, a decimal comma and a true minus sign.
fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        return "0".to_string();
    }
    text.replace('.', ",").replace('-', "\u{2212}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(change: impl FnOnce(&mut ReaderSettings)) -> ReaderSettings {
        let mut settings = ReaderSettings::default();
        change(&mut settings);
        settings
    }

    #[test]
    fn an_off_grid_size_goes_to_the_neighbouring_multiple() {
        let from = |size| settings(|s| s.font_size = size);
        assert_eq!(
            Stepper::FontSize.next(true, &from(11.3)),
            Some(LayoutSetting::FontSize(11.5))
        );
        assert_eq!(
            Stepper::FontSize.next(false, &from(11.3)),
            Some(LayoutSetting::FontSize(11.0))
        );
        assert_eq!(
            Stepper::FontSize.next(true, &from(11.5)),
            Some(LayoutSetting::FontSize(12.0))
        );
        assert_eq!(
            Stepper::FontSize.next(false, &from(11.5)),
            Some(LayoutSetting::FontSize(11.0))
        );
    }

    #[test]
    fn nothing_beyond_the_bounds() {
        let s = settings(|s| {
            s.font_size = s.max_font_size;
            s.line_height = 2.5;
            s.margin_width = s.max_margin_width;
            s.font_weight = 3.0;
        });
        let low = settings(|s| {
            s.font_size = s.min_font_size;
            s.line_height = 1.0;
            s.margin_width = s.min_margin_width;
            s.font_weight = -3.0;
        });
        for stepper in [
            Stepper::FontSize,
            Stepper::LineHeight,
            Stepper::MarginWidth,
            Stepper::FontWeight,
        ] {
            assert_eq!(stepper.next(true, &s), None, "{stepper:?}");
            assert!(stepper.next(false, &s).is_some(), "{stepper:?}");
            assert_eq!(stepper.next(false, &low), None, "{stepper:?}");
            assert!(stepper.next(true, &low).is_some(), "{stepper:?}");
        }
    }

    #[test]
    fn line_height_steps_do_not_drift() {
        let mut s = settings(|s| s.line_height = 1.2);
        let mut shown = Vec::new();
        for _ in 0..13 {
            match Stepper::LineHeight.next(true, &s) {
                Some(LayoutSetting::LineHeight(value)) => s.line_height = value,
                other => panic!("{other:?}"),
            }
            shown.push(Stepper::LineHeight.text(&s));
        }
        assert_eq!(shown[0], "1,3");
        assert_eq!(s.line_height, 2.5);
        assert_eq!(shown[12], "2,5");
    }

    #[test]
    fn margins_and_weight_step_by_one_and_a_half() {
        let s = settings(|s| {
            s.margin_width = 5;
            s.font_weight = 0.0;
        });
        assert_eq!(
            Stepper::MarginWidth.next(true, &s),
            Some(LayoutSetting::MarginWidth(6))
        );
        assert_eq!(
            Stepper::MarginWidth.next(false, &s),
            Some(LayoutSetting::MarginWidth(4))
        );
        assert_eq!(
            Stepper::FontWeight.next(true, &s),
            Some(LayoutSetting::FontWeight(0.5))
        );
        assert_eq!(
            Stepper::FontWeight.next(false, &s),
            Some(LayoutSetting::FontWeight(-0.5))
        );
    }

    #[test]
    fn a_typed_value_is_kept_within_the_bounds() {
        let s = settings(|_| ());
        let size = |text| Stepper::FontSize.parse(text, &s);
        assert_eq!(size("11,3"), Some(LayoutSetting::FontSize(11.3)));
        assert_eq!(size(" 12.5 "), Some(LayoutSetting::FontSize(12.5)));
        assert_eq!(size("99"), Some(LayoutSetting::FontSize(s.max_font_size)));
        assert_eq!(size("0"), Some(LayoutSetting::FontSize(s.min_font_size)));
        for text in ["", "abc", "1,2,3", "nan", "inf"] {
            assert_eq!(size(text), None, "{text:?}");
        }
        assert_eq!(
            Stepper::LineHeight.parse("3", &s),
            Some(LayoutSetting::LineHeight(2.5))
        );
        assert_eq!(
            Stepper::MarginWidth.parse("4,6", &s),
            Some(LayoutSetting::MarginWidth(5))
        );
        for text in ["-1,5", "\u{2212}1,5"] {
            assert_eq!(
                Stepper::FontWeight.parse(text, &s),
                Some(LayoutSetting::FontWeight(-1.5)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_weight_that_rounds_to_zero_has_no_sign() {
        for weight in [-0.0, -0.001, 0.001] {
            assert_eq!(
                Stepper::FontWeight.text(&settings(|s| s.font_weight = weight)),
                "0",
                "{weight}"
            );
        }
    }

    #[test]
    fn values_are_written_in_french_without_useless_decimals() {
        let text = |stepper: Stepper, s: ReaderSettings| stepper.text(&s);
        assert_eq!(
            text(Stepper::FontSize, settings(|s| s.font_size = 11.5)),
            "11,5"
        );
        assert_eq!(
            text(Stepper::FontSize, settings(|s| s.font_size = 12.0)),
            "12"
        );
        assert_eq!(
            text(Stepper::FontSize, settings(|s| s.font_size = 11.25)),
            "11,25"
        );
        assert_eq!(
            text(Stepper::LineHeight, settings(|s| s.line_height = 1.2)),
            "1,2"
        );
        assert_eq!(
            text(Stepper::MarginWidth, settings(|s| s.margin_width = 5)),
            "5 mm"
        );
        assert_eq!(
            text(Stepper::FontWeight, settings(|s| s.font_weight = 0.0)),
            "0"
        );
        assert_eq!(
            text(Stepper::FontWeight, settings(|s| s.font_weight = 0.5)),
            "+0,5"
        );
        assert_eq!(
            text(Stepper::FontWeight, settings(|s| s.font_weight = -1.0)),
            "−1"
        );
    }

    #[test]
    fn the_book_style_is_shown_and_toggled_the_other_way_round_from_the_setting() {
        for (ignored, shown) in [(true, "Non"), (false, "Oui")] {
            let s = settings(|s| s.ignore_document_css = ignored);
            assert_eq!(book_style_text(&s), shown);
            assert_eq!(toggled_book_style(&s), LayoutSetting::BookStyle(ignored));
        }
    }
}
