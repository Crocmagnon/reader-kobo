//! Matching of the library search: both the input and the text lose their accents and
//! ligatures, as in the X4 Pro's `LibraryText.cpp`.

use regex::Regex;
use std::borrow::Cow;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone)]
pub struct Pattern {
    regex: Regex,
    // Punctuation separates words and is otherwise ignored, which only input without any
    // regex syntax allows.
    words: bool,
}

impl Pattern {
    pub fn new(input: &str) -> Option<Pattern> {
        const SYNTAX: &str = r"\.*+?()[]{}|^$";

        if is_blank(input) {
            return None;
        }

        // Not lowercased: `\W` and `\w` differ.
        let unaccented = unaccent(input);
        let bare = split_words(&unaccented);
        let words = !bare.is_empty() && !input.contains(|c| SYNTAX.contains(c));
        let source = if words { &bare } else { unaccented.as_ref() };

        Regex::new(&format!("(?i){}", source))
            .map_err(|e| eprintln!("Can't create query: {:#}.", e))
            .ok()
            .map(|regex| Pattern { regex, words })
    }

    pub fn is_match(&self, text: &str) -> bool {
        let text = unaccent(text);
        if self.words {
            self.regex.is_match(&split_words(&text))
        } else {
            self.regex.is_match(&text)
        }
    }
}

pub(crate) fn is_blank(input: &str) -> bool {
    input.chars().all(|c| c == '.')
        || (input.chars().count() == 1 && input.chars().all(char::is_whitespace))
}

fn unaccent(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }

    let mut out = String::with_capacity(text.len());

    for c in text.nfd().filter(|c| !is_combining_mark(*c)) {
        // Letters without any decomposition, and typographic punctuation.
        match c {
            'Ø' | 'ø' => out.push('o'),
            'Æ' | 'æ' => out.push_str("ae"),
            'Œ' | 'œ' => out.push_str("oe"),
            'ẞ' | 'ß' => out.push_str("ss"),
            'Ł' | 'ł' => out.push('l'),
            'Ð' | 'ð' | 'Đ' | 'đ' => out.push('d'),
            'Þ' | 'þ' => out.push_str("th"),
            'ı' => out.push('i'),
            '‘' | '’' => out.push('\''),
            '“' | '”' => out.push('"'),
            '‐'..='―' => out.push('-'),
            c if c.is_whitespace() => out.push(' '),
            c => out.push(c),
        }
    }

    Cow::Owned(out)
}

fn split_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for word in text.split(|c: char| !c.is_alphanumeric() && c != '\'') {
        if !word.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use crate::metadata::{BookQuery, Info};

    fn finds(query: &str, info: &Info) -> bool {
        BookQuery::new(query).unwrap().is_match(info)
    }

    fn book(title: &str) -> Info {
        Info {
            title: title.to_string(),
            ..Info::default()
        }
    }

    // The text cases of the X4 Pro's `test/library_text`, each as (typed, title).
    #[test]
    fn search_ignores_accents_ligatures_and_punctuation() {
        let cases = [
            ("Etat", "État"),
            ("coeur", "Le Cœur"),
            ("l'ete", "L’Été"),
            ("pandemie", "pand\u{e9}mie"),
            ("pandemie", "pande\u{301}mie"),
            ("pandémie", "pande\u{301}mie"),
            ("eclipse totale", "E\u{301}clipse totale"),
            ("derriere les", "Derrie\u{300}re les collines"),
            ("soren", "Søren"),
            ("orsted", "Ørsted"),
            ("aesop", "Æsop"),
            ("strasse", "Straße"),
            ("lodz", "Łodz"),
            ("o'malley", "O’Malley"),
            ("eneide", "L’Énéide"),
            ("énéide", "L'Eneide"),
            ("a-b", "a—b"),
            ("a—b", "a-b"),
            ("\"quoted\"", "“quoted”"),
            ("untel t2 le poeme", "Le juge Untel.T2.Le poème"),
            ("jean-paul", "Jean Paul"),
            ("jean paul", "Jean-Paul"),
            ("spaced out", "  spaced   out  "),
            ("cote", "Le bureau d'à côté"),
            ("שלום", "\u{5e9}\u{5b8}\u{5c1}\u{5dc}\u{5d5}\u{5b9}\u{5dd}"),
            ("شكل", "شَكَّلَ"),
        ];
        let missed: Vec<_> = cases
            .iter()
            .filter(|(query, title)| !finds(query, &book(title)))
            .collect();
        assert!(missed.is_empty(), "not found: {:?}", missed);
    }

    // The regex crate is built without the tables of the named Unicode classes.
    #[test]
    fn perl_classes_and_case_work_but_named_unicode_classes_are_refused() {
        assert!(finds(r"(?i)\bÉTÉ\b \w+ \d\s", &book("été chaud 1 ")));
        for query in [r"\p{L}", r"\p{Greek}"] {
            assert!(BookQuery::new(query).is_none(), "{query}");
            assert!(crate::metadata::make_query(query).is_none(), "{query}");
        }
    }

    #[test]
    fn search_keeps_regular_expressions_and_selectors() {
        let info = Info {
            author: "Paul Éluard".to_string(),
            ..book("L’Été indien, tome 2")
        };
        for query in [
            "'t ^L'ét",
            "'t ^l.ete",
            "'t (cœur|été)",
            r"'t indien\W+tome\s\d$",
            r"'t \S+, tome",
            "'t [é]t[é]",
            "'a eluard",
            "ete 'a Éluard",
        ] {
            assert!(finds(query, &info), "{}", query);
        }
        for query in ["'t ^ete", "'a indien", "'t indien.2", "eluard ete"] {
            assert!(!finds(query, &info), "{}", query);
        }
    }

    #[test]
    fn search_skips_the_file_name_of_reader_hub_books() {
        let mut hub = book("Un titre");
        hub.file.path = "00000000000000000000000000000042-0123456789ab.epub".into();
        assert!(!finds("42", &hub));
        assert!(!finds("epub", &hub));
        assert!(finds("titre", &hub));

        let mut other = book("Un titre");
        other.file.path = "Séries/Tome_42.epub".into();
        assert!(finds("42", &other));
        assert!(finds("series tome 42", &other));
    }
}
