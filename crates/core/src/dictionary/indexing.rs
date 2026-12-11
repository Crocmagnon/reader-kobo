//! Parse and decode `*.index` files.
//!
//! Each dictionary file (`*.dict.dz)`) is accompanied by a `*.index` file containing a list of
//! words, together with its (byte) position in the dict file and its (byte) length. This module
//! provides functions to parse this index file.
//!
//! The position and the length of a definition is given in a semi-base64 encoding. It uses all
//! Latin letters (upper and lower case), all digits and additionally, `+` and `/`:
//!
//! `ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/`
//!
//! The calculation works as follows: `sum += x * 64^i`
//!
//! - `i` is the position within the string to calculate the number from and counts from right to
//!   left, starting at 0.
//! - `x` is the index within the array given above, i.e. `'a' == 26`.
//!
//! The sum makes up the index.

use std::fs::File;
use std::path::Path;
use std::io::{BufRead, BufReader};

use levenshtein::levenshtein;

use super::Metadata;
use super::errors::DictError;
use super::errors::DictError::*;

/// The index is partially loaded if `state` isn't `None`.
pub struct Index<R: BufRead> {
    pub entries: Vec<Entry>,
    pub state: Option<R>,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub headword: String,
    pub offset: u64,
    pub size: u64,
    pub original: Option<String>,
}

pub trait IndexReader {
    fn load_and_find(&mut self, headword: &str, fuzzy: bool, metadata: &Metadata) -> Vec<Entry>;
    fn find(&self, headword: &str, fuzzy: bool) -> Vec<Entry>;
}

fn normalize(entries: &mut Vec<Entry>, metadata: &Metadata) {
    for entry in entries.iter_mut() {
        let mut headword = if metadata.all_chars {
            entry.headword.clone()
        } else {
            entry.headword.chars()
                 .filter(|c| c.is_alphanumeric() || c.is_whitespace())
                 .collect()
        };

        if !metadata.case_sensitive {
            headword = headword.to_lowercase();
        }

        if headword != entry.headword {
            entry.original = Some(std::mem::replace(&mut entry.headword, headword));
        }
    }

    entries.sort_by(|a, b| a.headword.cmp(&b.headword));
}

impl<R: BufRead> IndexReader for Index<R> {
    fn load_and_find(&mut self, headword: &str, fuzzy: bool, metadata: &Metadata) -> Vec<Entry> {
        if let Some(br) = self.state.take() {
            let start = std::time::Instant::now();
            let has_dictfmt = self.entries.iter()
                                  .any(|e| e.headword.contains("dictfmt"));
            match parse_index(br, false) {
                Ok(mut index) => {
                    self.entries.append(&mut index.entries);
                    if !has_dictfmt {
                        normalize(&mut self.entries, metadata)
                    }
                    eprintln!("Dictionary index loaded: {} entries in {:.1} s (normalized: {}).",
                              self.entries.len(), start.elapsed().as_secs_f32(), !has_dictfmt);
                },
                Err(e) => eprintln!("Can't load dictionary index: {:#}.", e),
            }
        }
        self.find(headword, fuzzy)
    }

    fn find(&self, headword: &str, fuzzy: bool) -> Vec<Entry> {
        if fuzzy {
            self.entries.iter().filter(|entry| levenshtein(headword, &entry.headword) <= 1).cloned().collect()
        } else {
            if let Ok(mut i) = self.entries.binary_search_by_key(&headword, |entry| &entry.headword) {
                let mut results = vec![self.entries[i].clone()];
                let j = i;
                while i > 0 {
                    i -= 1;
                    if self.entries[i].headword != headword {
                        break;
                    }
                    results.insert(0, self.entries[i].clone());
                }
                i = j;
                while i < self.entries.len() - 1 {
                    i += 1;
                    if self.entries[i].headword != headword {
                        break;
                    }
                    results.push(self.entries[i].clone());
                }
                results
            } else {
                Vec::new()
            }
        }
    }
}

/// Get the assigned number for a character
/// If the character was unknown, an empty Err(()) is returned.
#[inline]
fn get_base(input: char) -> Option<u64> {
    match input {
        'A' ..= 'Z' => Some((input as u64) - 65), // 'A' should become 0
        'a' ..= 'z' => Some((input as u64) - 71), // 'a' should become 26, ...
        '0' ..= '9' => Some((input as u64) + 4), // 0 should become 52
        '+' => Some(62),
        '/' => Some(63),
        _ => None,
    }
}

/// Decode a number from a given String.
///
/// This function decodes a number from the format described in the module documentation. If
/// unknown characters/bytes are encountered, a `DictError` is returned.
pub fn decode_number(word: &str) -> Result<u64, DictError> {
    let mut index = 0u64;
    for (i, character) in word.chars().rev().enumerate() {
        index += match get_base(character) {
            Some(x) => x * 64u64.pow(i as u32),
            None => return Err(InvalidCharacter(character, None, Some(i))),
        };
    }
    Ok(index)
}

/// Parse a single line from the index file.
fn parse_line(line: &str, line_number: usize) -> Result<(&str, u64, u64, Option<&str>), DictError> {
    // First column: headword.
    let mut split = line.split('\t');
    let headword = split.next().ok_or(MissingColumnInIndex(line_number))?;

    // Second column: offset into file.
    let offset = split.next().ok_or(MissingColumnInIndex(line_number))?;
    let offset = decode_number(offset)?;

    // Third column: entry size.
    let size = split.next().ok_or(MissingColumnInIndex(line_number))?;
    let size = decode_number(size)?;

    // Fourth column: optional original headword.
    let original = split.next();

    Ok((headword, offset, size, original))
}

/// Parse the index for a dictionary from a given BufRead compatible object.
/// When `lazy` is `true`, the loop stops once all the metadata entries are parsed.
pub fn parse_index<B: BufRead>(mut br: B, lazy: bool) -> Result<Index<B>, DictError> {
    let mut info = false;
    let mut entries = Vec::new();
    let mut line_number = 0;
    let mut line = String::new();

    while let Ok(nb) = br.read_line(&mut line) {
        if nb == 0 {
            break;
        }
        let (headword, offset, size, original) = parse_line(line.trim_end(), line_number)?;

        entries.push(Entry {
            headword: headword.to_string(),
            offset,
            size,
            original: original.map(String::from),
        });

        if lazy {
            if !info && (headword.starts_with("00-database-") || headword.starts_with("00database")) {
                info = true;
            } else if info && !headword.starts_with("00-database-") && !headword.starts_with("00database") {
                break;
            }
        }
        line_number += 1;
        line.clear();
    }

    let state = if lazy {
        Some(br)
    } else {
        None
    };

    Ok(Index { entries, state })
}

/// Parse the index for a dictionary from a given path.
pub fn parse_index_from_file<P: AsRef<Path>>(path: P, lazy: bool) -> Result<Index<BufReader<File>>, DictError> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    parse_index(reader, lazy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Empty;

    const PATH_CASE_SENSITIVE_INDEX: &str = "src/dictionary/testdata/case_sensitive_dict.index";
    const PATH_CASE_INSENSITIVE_INDEX: &str = "src/dictionary/testdata/case_insensitive_dict.index";

    #[test]
    fn test_index_find() {
        let words = vec![
            Entry{
                headword: String::from("bar"),
                offset: 0,
                size: 8,
                original: None,
            },
            Entry{
                headword: String::from("baz"),
                offset: 8,
                size: 4,
                original: None,
            },
            Entry{
                headword: String::from("foo"),
                offset: 12,
                size: 4,
                original: None,
            },
        ];

        let index: Index<Empty> = Index{
            entries: words,
            state: None,
        };

        let r = index.find("apples", false);
        assert!(r.is_empty());

        let r = index.find("baz", false);
        assert!(!r.is_empty());
        assert_eq!(r.len(), 1);
        assert_eq!(r.first().unwrap().headword, "baz");

        let r = index.find("bas", true);
        assert!(!r.is_empty());
        assert_eq!(r.len(), 2);
        assert_eq!(r.first().unwrap().headword, "bar");
    }

    #[test]
    // Make sure that a lazy load does not inadvertently skip a word when it returns to BufRead
    fn test_index_load_and_find() {
        let r = parse_index_from_file(PATH_CASE_INSENSITIVE_INDEX, true);
        assert!(r.is_ok());

        let mut index = r.unwrap();
        assert_eq!(index.entries[0].headword, "00-database-allchars");
        assert_eq!(index.entries.last().unwrap().headword, "bar");

        let r = index.load_and_find("bar", false, &Metadata{ all_chars: true, case_sensitive: false });
        assert!(!r.is_empty());

        let r = index.load_and_find("foo", false, &Metadata{ all_chars: true, case_sensitive: false });
        assert!(!r.is_empty());
    }

    #[test]
    fn test_parse_index_from_file() {
        let r = parse_index_from_file(PATH_CASE_INSENSITIVE_INDEX, false);
        assert!(r.is_ok());

        let index = r.unwrap();
        assert_eq!(index.entries[0].headword, "00-database-allchars");
        assert_eq!(index.entries.last().unwrap().headword, "あいおい");
    }

    #[test]
    fn test_parse_index_from_file_lazy() {
        let r = parse_index_from_file(PATH_CASE_INSENSITIVE_INDEX, true);
        assert!(r.is_ok());

        let index = r.unwrap();
        assert_eq!(index.entries[0].headword, "00-database-allchars");
        assert_eq!(index.entries.last().unwrap().headword, "bar");
    }

    #[test]
    fn test_parse_index_from_file_handles_case_insensitivity() {
        let r = parse_index_from_file(PATH_CASE_INSENSITIVE_INDEX, false);
        assert!(r.is_ok());

        let index = r.unwrap();

        let r = index.find("bar", false);
        assert!(!r.is_empty());
        assert_eq!(r.first().unwrap().headword, "bar");
    }

    #[test]
    fn test_parse_index_from_file_handles_case_sensitivity() {
        let r = parse_index_from_file(PATH_CASE_SENSITIVE_INDEX, false);
        assert!(r.is_ok());

        let index = r.unwrap();

        let r = index.find("Bar", false);
        assert!(!r.is_empty());
        assert_eq!(r.first().unwrap().headword, "Bar");
    }

    // Indexes not written by dictfmt (reader.dict's, for one) are sorted their own way: their
    // headwords are normalized and sorted again on the first lookup.
    #[test]
    fn test_load_and_find_normalizes_an_index_not_written_by_dictfmt() {
        let index = "\
00-database-short\tA\tB
été\tC\tD
Maison\tE\tF
maison\tG\tH
porte-monnaie\tI\tJ
portemonnaie\tK\tL
Zèbre\tM\tN
";
        let mut index = parse_index(std::io::Cursor::new(index), true).unwrap();
        let metadata = Metadata { all_chars: false, case_sensitive: false };

        let r = index.load_and_find("maison", false, &metadata);
        let found: Vec<_> = r.iter().map(|e| (e.original.as_deref(), e.offset)).collect();
        assert_eq!(found, vec![(Some("Maison"), decode_number("E").unwrap()),
                               (None, decode_number("G").unwrap())]);

        let r = index.load_and_find("portemonnaie", false, &metadata);
        assert_eq!(r.iter().map(|e| e.original.as_deref()).collect::<Vec<_>>(),
                   vec![Some("porte-monnaie"), None]);

        let headwords: Vec<_> = index.entries.iter().map(|e| e.headword.as_str()).collect();
        assert_eq!(headwords, vec!["00databaseshort", "maison", "maison", "portemonnaie",
                                   "portemonnaie", "zèbre", "été"]);
    }
}
