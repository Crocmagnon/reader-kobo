//! A dict format (`*.dict`) reader crate.
//!
//! This crate can read dictionaries in the dict format, as used by dictd. It supports both
//! uncompressed and compressed dictionaries.

mod dictreader;
mod errors;
mod indexing;
mod sorted;

use std::path::Path;

use self::dictreader::DictReader;
use self::indexing::{Entry, IndexReader};
pub use self::sorted::sort_index;
use self::sorted::SortedIndex;

const APOSTROPHES: [char; 2] = ['\'', '’'];
const ELIDED_WORDS: [&str; 13] = [
    "l", "d", "j", "m", "t", "s", "n", "c", "qu", "jusqu", "lorsqu", "puisqu", "quoiqu",
];

// What follows the French elided word `word` starts with, if any.
fn strip_elision(word: &str) -> Option<&str> {
    let (elided, rest) = word.split_once(APOSTROPHES)?;
    let elided = elided.to_lowercase();
    (!rest.is_empty() && ELIDED_WORDS.contains(&elided.as_str())).then_some(rest)
}

/// A dictionary wrapper.
///
/// A dictionary is made up of a `*.dict` or `*.dict.dz` file with the actual content and a
/// `*.index` file with a list of all headwords and with positions in the dict file + length
/// information. It provides a convenience function to look up headwords directly, without caring
/// about the details of the index and the underlying dict format.
pub struct Dictionary {
    content: Box<dyn DictReader>,
    index: Box<dyn IndexReader>,
    metadata: Metadata,
}

/// The special metadata entries that we care about.
///
/// These entries should appear close to the beginning of the index file.
pub struct Metadata {
    pub all_chars: bool,
    pub case_sensitive: bool,
}

impl Metadata {
    fn of(index: &dyn IndexReader) -> Metadata {
        let all_chars = !index.find_metadata("00-database-allchars").is_empty();
        let word = if all_chars {
            "00-database-case-sensitive"
        } else {
            "00databasecasesensitive"
        };
        let case_sensitive = !index.find_metadata(word).is_empty();
        Metadata {
            all_chars,
            case_sensitive,
        }
    }
}

impl Dictionary {
    /// Look up a word in a dictionary.
    ///
    /// Words are looked up in the index and then retrieved from the dict file. If no word was
    /// found, the returned vector is empty. Errors result from the parsing of the underlying files.
    pub fn lookup(
        &mut self,
        word: &str,
        fuzzy: bool,
    ) -> Result<Vec<[String; 2]>, errors::DictError> {
        let entries = self.find_entries(word, fuzzy);
        let mut results = Vec::new();
        for entry in entries.into_iter() {
            results.push([
                entry.original.unwrap_or(entry.headword),
                self.content.fetch_definition(entry.offset, entry.size)?,
            ]);
        }
        Ok(results)
    }

    // A word behind an elided one (« l'homme ») is looked up whole, then on its own. The whole
    // word has to be spelled with its apostrophe: without it, « l'homme » would be « Lhomme ».
    fn find_entries(&mut self, word: &str, fuzzy: bool) -> Vec<Entry> {
        let Some(rest) = strip_elision(word) else {
            return self.find_word(word, fuzzy);
        };
        let straight = word.replace('’', "'");
        for spelling in [straight.replace('\'', "’"), straight] {
            let mut entries = self.find_word(&spelling, false);
            // An index written by dictfmt has dropped the apostrophes for good.
            entries.retain(|entry| {
                (self.index.is_dictfmt() && entry.original.is_none())
                    || entry
                        .original
                        .as_ref()
                        .unwrap_or(&entry.headword)
                        .contains(APOSTROPHES)
            });
            if !entries.is_empty() {
                return if fuzzy {
                    self.find_word(word, true)
                } else {
                    entries
                };
            }
        }
        self.find_word(rest, fuzzy)
    }

    fn find_word(&mut self, word: &str, fuzzy: bool) -> Vec<Entry> {
        let mut query = word.to_string();
        if !self.metadata.case_sensitive {
            query = query.to_lowercase();
        }
        if !self.metadata.all_chars {
            query = query
                .chars()
                .filter(|c| c.is_alphanumeric() || c.is_whitespace())
                .collect();
        }
        self.index.load_and_find(&query, fuzzy, &self.metadata)
    }

    /// Retreive metadata from the dictionaries.
    ///
    /// The metadata headwords start with `00-database-` or `00database`.
    pub fn metadata(&mut self, name: &str) -> Result<String, errors::DictError> {
        let mut query = format!("00-database-{}", name);
        if !self.metadata.all_chars {
            query = query.replace(|c: char| !c.is_alphanumeric(), "");
        }
        let entries = self.index.find_metadata(&query);
        let entry = entries
            .get(0)
            .ok_or_else(|| errors::DictError::WordNotFound(name.into()))?;
        self.content
            .fetch_definition(entry.offset, entry.size)
            .map(|def| {
                let start = def
                    .find('\n')
                    .filter(|pos| *pos < def.len() - 1)
                    .unwrap_or(0);
                def[start..].trim().to_string()
            })
    }

    /// Get the short name.
    ///
    /// This returns the short name of a dictionary. This corresponds to the
    /// value passed to the `-s` option of `dictfmt`.
    pub fn short_name(&mut self) -> Result<String, errors::DictError> {
        self.metadata("short")
    }
}

/// Load dictionary from given paths
///
/// A dictionary is made of an index and a dictionary (data) file, both are opened from the given
/// input file names. Gzipped files with the suffix `.dz` will be handled automatically.
pub fn load_dictionary_from_file<P: AsRef<Path>>(
    content_path: P,
    index_path: P,
) -> Result<Dictionary, errors::DictError> {
    let content = dictreader::load_dict(content_path)?;
    let index: Box<dyn IndexReader> = match SortedIndex::open(index_path.as_ref())? {
        Some(index) => Box::new(index),
        None => Box::new(indexing::parse_index_from_file(index_path, true)?),
    };
    Ok(load_dictionary(content, index))
}

/// Load dictionary from given `DictReader` and `Index`.
///
/// A dictionary is made of an index and a dictionary (data). Both are required for look up. This
/// function allows abstraction from the underlying source by only requiring a
/// `dictReader` as trait object. This way, dictionaries from RAM or similar can be
/// implemented.
pub fn load_dictionary(content: Box<dyn DictReader>, index: Box<dyn IndexReader>) -> Dictionary {
    let metadata = Metadata::of(index.as_ref());
    Dictionary {
        content,
        index,
        metadata,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH_CASE_SENSITIVE_DICT: &str = "src/dictionary/testdata/case_sensitive_dict.dict";
    const PATH_CASE_SENSITIVE_INDEX: &str = "src/dictionary/testdata/case_sensitive_dict.index";
    const PATH_CASE_INSENSITIVE_DICT: &str = "src/dictionary/testdata/case_insensitive_dict.dict";
    const PATH_CASE_INSENSITIVE_INDEX: &str = "src/dictionary/testdata/case_insensitive_dict.index";

    fn assert_dict_word_exists(
        mut dict: Dictionary,
        headword: &str,
        definition: &str,
    ) -> Dictionary {
        let r = dict.lookup(headword, false);
        assert!(r.is_ok());
        let search = r.unwrap();
        assert_eq!(search.len(), 1);
        assert!(search[0][1].contains(definition));

        dict
    }

    #[test]
    fn test_load_dictionary_from_file() {
        let r = load_dictionary_from_file(PATH_CASE_INSENSITIVE_DICT, PATH_CASE_INSENSITIVE_INDEX);
        assert!(r.is_ok());
    }

    #[test]
    fn test_dictionary_lookup_case_insensitive() {
        let r = load_dictionary_from_file(PATH_CASE_INSENSITIVE_DICT, PATH_CASE_INSENSITIVE_INDEX);
        let mut dict = r.unwrap();

        dict = assert_dict_word_exists(dict, "bar", "test for case-sensitivity");
        dict = assert_dict_word_exists(dict, "Bar", "test for case-sensitivity");
        assert_dict_word_exists(dict, "straße", "test for non-latin case-sensitivity");
    }

    #[test]
    fn test_dictionary_lookup_case_insensitive_fuzzy() {
        let r = load_dictionary_from_file(PATH_CASE_INSENSITIVE_DICT, PATH_CASE_INSENSITIVE_INDEX);
        let mut dict = r.unwrap();

        let r = dict.lookup("ba", true);
        assert!(r.is_ok());
        let search = r.unwrap();
        assert_eq!(search.len(), 1);
        assert_eq!(search[0][0], "bar");
        assert!(search[0][1].contains("test for case-sensitivity"));
    }

    #[test]
    fn test_dictionary_lookup_case_sensitive() {
        let r = load_dictionary_from_file(PATH_CASE_SENSITIVE_DICT, PATH_CASE_SENSITIVE_INDEX);
        let mut dict = r.unwrap();

        dict = assert_dict_word_exists(dict, "Bar", "test for case-sensitivity");
        dict = assert_dict_word_exists(dict, "straße", "test for non-latin case-sensitivity");

        let r = dict.lookup("bar", false);
        assert!(r.unwrap().is_empty());

        let r = dict.lookup("strasse", false);
        assert!(r.unwrap().is_empty());
    }

    #[test]
    fn test_dictionary_lookup_case_sensitive_fuzzy() {
        let r = load_dictionary_from_file(PATH_CASE_SENSITIVE_DICT, PATH_CASE_SENSITIVE_INDEX);
        let mut dict = r.unwrap();

        let r = dict.lookup("Ba", true);
        assert!(r.is_ok());
        let search = r.unwrap();
        assert_eq!(search.len(), 1);
        assert_eq!(search[0][0], "Bar");
        assert!(search[0][1].contains("test for case-sensitivity"));
    }

    struct NoContent;

    impl DictReader for NoContent {
        fn fetch_definition(&mut self, _: u64, _: u64) -> Result<String, errors::DictError> {
            Ok(String::new())
        }
    }

    fn dictionary_of(metadata: &[&str], headwords: &[&str]) -> Dictionary {
        let lines: String = metadata
            .iter()
            .chain(headwords)
            .map(|headword| format!("{headword}\tA\tB\n"))
            .collect();
        let index = indexing::parse_index(std::io::Cursor::new(lines), true).unwrap();
        load_dictionary(Box::new(NoContent), Box::new(index))
    }

    fn found(dict: &mut Dictionary, word: &str, fuzzy: bool) -> Vec<String> {
        let results = dict.lookup(word, fuzzy).unwrap();
        results.into_iter().map(|[headword, _]| headword).collect()
    }

    const FRENCH: &[&str] = &[
        "abord",
        "aujourd’hui",
        "Dun",
        "d'abord",
        "elle",
        "est",
        "homme",
        "hui",
        "il",
        "Lhomme",
        "Nest",
        "Quil",
        "un",
    ];

    // As reader.dict's: not written by dictfmt, so the original spellings are known.
    #[test]
    fn test_lookup_behind_an_elision() {
        let mut dict = dictionary_of(&["00-database-short"], FRENCH);
        for (word, headword) in [
            ("l'homme", "homme"),
            ("l’homme", "homme"),
            ("L'homme", "homme"),
            ("L’HOMME", "homme"),
            ("d'un", "un"),
            ("n'est", "est"),
            ("qu'il", "il"),
            ("Qu’il", "il"),
            ("lorsqu'elle", "elle"),
            ("Jusqu’il", "il"),
            ("puisqu'elle", "elle"),
            ("quoiqu'il", "il"),
            ("j'est", "est"),
            ("m'est", "est"),
            ("t'est", "est"),
            ("s'il", "il"),
            ("c'est", "est"),
        ] {
            assert_eq!(found(&mut dict, word, false), [headword], "{word}");
        }
    }

    #[test]
    fn test_a_whole_word_wins_over_the_word_behind_its_elision() {
        let mut dict = dictionary_of(&["00-database-short"], FRENCH);
        for (word, headword) in [
            ("d'abord", "d'abord"),
            ("D’abord", "d'abord"),
            ("aujourd'hui", "aujourd’hui"),
            ("lhomme", "Lhomme"),
            ("Dun", "Dun"),
        ] {
            assert_eq!(found(&mut dict, word, false), [headword], "{word}");
        }
    }

    #[test]
    fn test_fuzzy_lookup_behind_an_elision() {
        let mut dict = dictionary_of(&["00-database-short"], FRENCH);
        assert_eq!(found(&mut dict, "l'hommme", false), Vec::<String>::new());
        assert_eq!(found(&mut dict, "l'hommme", true), ["homme"]);
    }

    #[test]
    fn test_lookup_leaves_other_apostrophes_alone() {
        let mut dict = dictionary_of(
            &["00-database-short"],
            &["don't", "it's", "s", "t", "O'Brien", "Brien"],
        );
        for (word, headword) in [
            ("don't", "don't"),
            ("Don’t", "don't"),
            ("it's", "it's"),
            ("O'Brien", "O'Brien"),
        ] {
            assert_eq!(found(&mut dict, word, false), [headword], "{word}");
        }
    }

    #[test]
    fn test_lookup_behind_an_elision_when_apostrophes_are_indexed() {
        let mut dict = dictionary_of(
            &["00-database-allchars"],
            &["aujourd'hui", "d’abord", "abord", "homme"],
        );
        for (word, headword) in [
            ("L’homme", "homme"),
            ("d'abord", "d’abord"),
            ("d’abord", "d’abord"),
        ] {
            assert_eq!(found(&mut dict, word, false), [headword], "{word}");
        }
    }

    // dictfmt drops the apostrophes from the index: a whole word can't be told apart from a
    // word written without one.
    #[test]
    fn test_lookup_behind_an_elision_in_a_dictfmt_index() {
        let mut dict = dictionary_of(
            &["00databasedictfmt1130", "00databaseshort"],
            &["abord", "dabord", "homme"],
        );
        assert_eq!(found(&mut dict, "l'homme", false), ["homme"]);
        assert_eq!(found(&mut dict, "d'abord", false), ["dabord"]);
    }
}
