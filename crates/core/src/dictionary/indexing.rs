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
use std::io::{BufRead, BufReader};
use std::path::Path;

use super::errors::DictError;
use super::errors::DictError::*;
use super::Metadata;

/// The index is partially loaded if `state` isn't `None`.
pub struct Index<R: BufRead> {
    pub entries: Entries,
    pub state: Option<R>,
    /// Written by dictfmt: its headwords are already normalized and sorted.
    pub dictfmt: bool,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub headword: String,
    pub offset: u64,
    pub size: u64,
    pub original: Option<String>,
}

/// The entries of an index. A big dictionary has millions of them and the e-reader has little
/// memory: no allocation per entry, and never a second list.
#[derive(Default)]
pub struct Entries {
    /// Each headword, immediately followed by its original, if any.
    text: String,
    records: Vec<Record>,
}

struct Record {
    start: u32,
    headword_len: u32,
    original_len: u32,
    offset: u32,
    size: u32,
}

const NO_ORIGINAL: u32 = u32::MAX;

impl Record {
    fn headword<'a>(&self, text: &'a str) -> &'a str {
        &text[self.start as usize..][..self.headword_len as usize]
    }

    fn original<'a>(&self, text: &'a str) -> Option<&'a str> {
        (self.original_len != NO_ORIGINAL).then(|| {
            &text[self.start as usize + self.headword_len as usize..][..self.original_len as usize]
        })
    }

    fn to_entry(&self, text: &str) -> Entry {
        Entry {
            headword: self.headword(text).to_string(),
            offset: self.offset.into(),
            size: self.size.into(),
            original: self.original(text).map(String::from),
        }
    }
}

impl Entries {
    /// Returns `None`, and adds nothing, if a value doesn't fit in 32 bits.
    fn push(
        &mut self,
        headword: &str,
        offset: u64,
        size: u64,
        original: Option<&str>,
    ) -> Option<()> {
        let offset = u32::try_from(offset).ok()?;
        let size = u32::try_from(size).ok()?;
        let length = headword.len() + original.map_or(0, str::len);
        // Every entry takes some room, so that `start` gives the order of insertion.
        let padding = usize::from(length == 0);
        let start = self.text.len();

        if start + length + padding >= NO_ORIGINAL as usize {
            return None;
        }

        self.text.push_str(headword);
        self.text.push_str(original.unwrap_or_default());
        if padding > 0 {
            self.text.push('\0');
        }
        self.records.push(Record {
            start: start as u32,
            headword_len: headword.len() as u32,
            original_len: original.map_or(NO_ORIGINAL, |o| o.len() as u32),
            offset,
            size,
        });
        Some(())
    }

    /// Adds an entry as written in the index, or with its headword normalized according to
    /// `normalization`.
    fn add(
        &mut self,
        headword: &str,
        offset: u64,
        size: u64,
        original: Option<&str>,
        normalization: Option<&Metadata>,
        line_number: usize,
    ) -> Result<(), DictError> {
        let normalized = normalization.map(|metadata| normalize(headword, metadata));
        let (headword, original) = match normalized.as_deref() {
            Some(normalized) if normalized != headword => (normalized, Some(headword)),
            _ => (headword, original),
        };
        self.push(headword, offset, size, original).ok_or_else(|| {
            InvalidFileFormat(format!("line {}: the index is too big", line_number), None)
        })
    }

    fn len(&self) -> usize {
        self.records.len()
    }

    fn get(&self, i: usize) -> Entry {
        self.records[i].to_entry(&self.text)
    }

    fn headword(&self, i: usize) -> &str {
        self.records[i].headword(&self.text)
    }

    /// Entries sharing a headword stay in their order of insertion.
    fn sort(&mut self) {
        let text = &self.text;
        // A stable sort would allocate half as much as the records again.
        self.records.sort_unstable_by(|a, b| {
            a.headword(text)
                .cmp(b.headword(text))
                .then(a.start.cmp(&b.start))
        });
    }

    pub fn iter(&self) -> impl Iterator<Item = Entry> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }

    fn shrink_to_fit(&mut self) {
        self.text.shrink_to_fit();
        self.records.shrink_to_fit();
    }
}

pub trait IndexReader: Send {
    fn load_and_find(&mut self, headword: &str, fuzzy: bool, metadata: &Metadata) -> Vec<Entry>;
    fn find(&self, headword: &str, fuzzy: bool) -> Vec<Entry>;
    fn is_dictfmt(&self) -> bool;

    /// Looks up a metadata entry, before the index is loaded.
    fn find_metadata(&self, headword: &str) -> Vec<Entry> {
        self.find(headword, false)
    }
}

/// Whether at most one character has to be inserted, removed or replaced to get `b` from `a`.
pub fn within_one_edit(a: &str, b: &str) -> bool {
    // One edit changes the length by one character at most.
    if a.len().abs_diff(b.len()) > 4 {
        return false;
    }
    let (mut a, mut b) = (a.chars(), b.chars());
    loop {
        let (rest_a, rest_b) = (a.as_str(), b.as_str());
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => (),
            (None, None) => return true,
            (x, y) => {
                return (x.is_some() && y.is_some() && a.as_str() == b.as_str())
                    || (x.is_some() && a.as_str() == rest_b)
                    || (y.is_some() && b.as_str() == rest_a);
            }
        }
    }
}

fn normalize(headword: &str, metadata: &Metadata) -> String {
    let mut headword = if metadata.all_chars {
        headword.to_string()
    } else {
        headword
            .chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .collect()
    };

    if !metadata.case_sensitive {
        headword = headword.to_lowercase();
    }

    headword
}

impl<R: BufRead + Send> Index<R> {
    /// The entries already loaded followed by the rest of the index, leaving `self` untouched.
    fn load_all(&self, mut br: R, normalization: Option<&Metadata>) -> Result<Entries, DictError> {
        let mut entries = Entries::default();

        for i in 0..self.entries.len() {
            let entry = self.entries.get(i);
            entries.add(
                &entry.headword,
                entry.offset,
                entry.size,
                entry.original.as_deref(),
                normalization,
                i,
            )?;
        }

        read_entries(&mut br, false, normalization, &mut entries)?;

        if normalization.is_some() {
            entries.sort();
        }

        entries.shrink_to_fit();
        Ok(entries)
    }

    /// All the entries of a lazily parsed index, sorted by headword, and whether dictfmt wrote
    /// it.
    pub fn into_sorted(mut self) -> Result<(Entries, bool), DictError> {
        let metadata = Metadata::of(&self);
        if let Some(br) = self.state.take() {
            self.entries = self.load_all(br, (!self.dictfmt).then_some(&metadata))?;
        }
        // Normalizing sorts the entries: only dictfmt's are left as written.
        if self.dictfmt {
            self.entries.sort();
        }
        Ok((self.entries, self.dictfmt))
    }
}

impl<R: BufRead + Send> IndexReader for Index<R> {
    fn load_and_find(&mut self, headword: &str, fuzzy: bool, metadata: &Metadata) -> Vec<Entry> {
        if let Some(br) = self.state.take() {
            let start = std::time::Instant::now();
            match self.load_all(br, (!self.dictfmt).then_some(metadata)) {
                Ok(entries) => {
                    self.entries = entries;
                    eprintln!(
                        "Dictionary index loaded: {} entries in {:.1} s (normalized: {}).",
                        self.entries.len(),
                        start.elapsed().as_secs_f32(),
                        !self.dictfmt
                    );
                }
                Err(e) => eprintln!("Can't load dictionary index: {:#}.", e),
            }
        }
        self.find(headword, fuzzy)
    }

    fn is_dictfmt(&self) -> bool {
        self.dictfmt
    }

    fn find(&self, headword: &str, fuzzy: bool) -> Vec<Entry> {
        let Entries { text, records } = &self.entries;
        if fuzzy {
            records
                .iter()
                .filter(|record| within_one_edit(headword, record.headword(text)))
                .map(|record| record.to_entry(text))
                .collect()
        } else {
            if let Ok(i) = records.binary_search_by(|record| record.headword(text).cmp(headword)) {
                let same = |record: &&Record| record.headword(text) == headword;
                let first = i - records[..i].iter().rev().take_while(same).count();
                let end = i + records[i..].iter().take_while(same).count();
                records[first..end]
                    .iter()
                    .map(|record| record.to_entry(text))
                    .collect()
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
        'A'..='Z' => Some((input as u64) - 65), // 'A' should become 0
        'a'..='z' => Some((input as u64) - 71), // 'a' should become 26, ...
        '0'..='9' => Some((input as u64) + 4),  // 0 should become 52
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
pub fn parse_line(
    line: &str,
    line_number: usize,
) -> Result<(&str, u64, u64, Option<&str>), DictError> {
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

/// Append the entries of `br` to `entries`, normalized according to `normalization`.
/// When `lazy` is `true`, the loop stops once all the metadata entries are parsed.
fn read_entries<B: BufRead>(
    br: &mut B,
    lazy: bool,
    normalization: Option<&Metadata>,
    entries: &mut Entries,
) -> Result<(), DictError> {
    let mut info = false;
    let mut line_number = 0;
    let mut line = String::new();

    while let Ok(nb) = br.read_line(&mut line) {
        if nb == 0 {
            break;
        }
        let (headword, offset, size, original) = parse_line(line.trim_end(), line_number)?;

        entries.add(headword, offset, size, original, normalization, line_number)?;

        if lazy {
            if !info && (headword.starts_with("00-database-") || headword.starts_with("00database"))
            {
                info = true;
            } else if info
                && !headword.starts_with("00-database-")
                && !headword.starts_with("00database")
            {
                break;
            }
        }
        line_number += 1;
        line.clear();
    }

    Ok(())
}

/// Parse the index for a dictionary from a given BufRead compatible object.
/// When `lazy` is `true`, the loop stops once all the metadata entries are parsed.
pub fn parse_index<B: BufRead>(mut br: B, lazy: bool) -> Result<Index<B>, DictError> {
    let mut entries = Entries::default();
    read_entries(&mut br, lazy, None, &mut entries)?;

    let state = if lazy { Some(br) } else { None };

    // dictfmt names itself among the metadata, which even a lazy load reads.
    let dictfmt = (0..entries.len()).any(|i| entries.headword(i).contains("dictfmt"));

    Ok(Index {
        entries,
        state,
        dictfmt,
    })
}

/// Parse the index for a dictionary from a given path.
pub fn parse_index_from_file<P: AsRef<Path>>(
    path: P,
    lazy: bool,
) -> Result<Index<BufReader<File>>, DictError> {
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
    fn test_within_one_edit_agrees_with_levenshtein() {
        let mut words = vec![String::new()];
        for start in 0.. {
            let Some(word) = words.get(start).cloned() else {
                break;
            };
            if word.chars().count() < 4 {
                words.extend(['a', 'b', 'é', '𜳜'].map(|c| format!("{word}{c}")));
            }
        }
        for a in &words {
            for b in &words {
                let expected = levenshtein::levenshtein(a, b) <= 1;
                assert_eq!(within_one_edit(a, b), expected, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn test_index_find() {
        let mut entries = Entries::default();
        entries.push("bar", 0, 8, None).unwrap();
        entries.push("baz", 8, 4, None).unwrap();
        entries.push("foo", 12, 4, None).unwrap();

        let index: Index<Empty> = Index {
            entries,
            state: None,
            dictfmt: false,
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
        assert_eq!(index.entries.get(0).headword, "00-database-allchars");
        assert_eq!(index.entries.get(index.entries.len() - 1).headword, "bar");

        let r = index.load_and_find(
            "bar",
            false,
            &Metadata {
                all_chars: true,
                case_sensitive: false,
            },
        );
        assert!(!r.is_empty());

        let r = index.load_and_find(
            "foo",
            false,
            &Metadata {
                all_chars: true,
                case_sensitive: false,
            },
        );
        assert!(!r.is_empty());
    }

    #[test]
    fn test_parse_index_from_file() {
        let r = parse_index_from_file(PATH_CASE_INSENSITIVE_INDEX, false);
        assert!(r.is_ok());

        let index = r.unwrap();
        assert_eq!(index.entries.get(0).headword, "00-database-allchars");
        assert_eq!(
            index.entries.get(index.entries.len() - 1).headword,
            "あいおい"
        );
    }

    #[test]
    fn test_parse_index_from_file_lazy() {
        let r = parse_index_from_file(PATH_CASE_INSENSITIVE_INDEX, true);
        assert!(r.is_ok());

        let index = r.unwrap();
        assert_eq!(index.entries.get(0).headword, "00-database-allchars");
        assert_eq!(index.entries.get(index.entries.len() - 1).headword, "bar");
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
        let metadata = Metadata {
            all_chars: false,
            case_sensitive: false,
        };

        let r = index.load_and_find("maison", false, &metadata);
        let found: Vec<_> = r
            .iter()
            .map(|e| (e.original.as_deref(), e.offset))
            .collect();
        assert_eq!(
            found,
            vec![
                (Some("Maison"), decode_number("E").unwrap()),
                (None, decode_number("G").unwrap())
            ]
        );

        let r = index.load_and_find("portemonnaie", false, &metadata);
        assert_eq!(
            r.iter().map(|e| e.original.as_deref()).collect::<Vec<_>>(),
            vec![Some("porte-monnaie"), None]
        );

        let headwords: Vec<_> = (0..index.entries.len())
            .map(|i| index.entries.headword(i))
            .collect();
        assert_eq!(
            headwords,
            vec![
                "00databaseshort",
                "maison",
                "maison",
                "portemonnaie",
                "portemonnaie",
                "zèbre",
                "été"
            ]
        );
    }

    const WORDS_ONLY: Metadata = Metadata {
        all_chars: false,
        case_sensitive: false,
    };

    fn offsets(entries: &[Entry]) -> Vec<u64> {
        entries.iter().map(|e| e.offset).collect()
    }

    // More entries than an unstable sort handles with a stable insertion sort.
    #[test]
    fn test_entries_sharing_a_headword_keep_the_order_of_the_index() {
        let mut lines = String::from("00-database-short\tA\tB\n");
        let mut words = Vec::new();
        let mut empty = Vec::new();
        for i in 0..600u64 {
            let offset = format!("B{}", char::from(b'A' + (i % 26) as u8));
            let headword = ["word", "Word!", "other", ""][i as usize % 4];
            lines.push_str(&format!("{headword}\t{offset}\tB\n"));
            let offset = decode_number(&offset).unwrap();
            match headword {
                "" => empty.push(offset),
                "other" => (),
                _ => words.push(offset),
            }
        }
        let mut index = parse_index(std::io::Cursor::new(lines), true).unwrap();

        assert_eq!(
            offsets(&index.load_and_find("word", false, &WORDS_ONLY)),
            words
        );
        assert_eq!(offsets(&index.find("", false)), empty);
    }

    #[test]
    fn test_load_and_find_leaves_a_dictfmt_index_as_written() {
        let lines = "\
00databasedictfmt1130\tA\tB
00databaseshort\tA\tB
zeta\tC\tD\tZeta!
Alpha\tE\tF
";
        let mut index = parse_index(std::io::Cursor::new(lines), true).unwrap();
        index.load_and_find("zeta", false, &WORDS_ONLY);

        let entries: Vec<_> = (0..index.entries.len())
            .map(|i| index.entries.get(i))
            .collect();
        assert_eq!(
            entries
                .iter()
                .map(|e| (e.headword.as_str(), e.original.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                ("00databasedictfmt1130", None),
                ("00databaseshort", None),
                ("zeta", Some("Zeta!")),
                ("Alpha", None)
            ]
        );
    }

    #[test]
    fn test_load_and_find_keeps_the_original_column_of_an_unchanged_headword() {
        let lines = "00-database-short\tA\tB\nzeta\tC\tD\tZeta!\nEta\tE\tF\tETA\n";
        let mut index = parse_index(std::io::Cursor::new(lines), true).unwrap();

        let r = index.load_and_find("zeta", false, &WORDS_ONLY);
        assert_eq!(r[0].original.as_deref(), Some("Zeta!"));
        let r = index.find("eta", false);
        assert_eq!(r[0].original.as_deref(), Some("Eta"));
    }

    #[test]
    fn test_a_failed_load_keeps_the_metadata_entries_only() {
        for bad_line in ["no columns", "huge\tEAAAAA\tB", "huge\tB\tEAAAAA"] {
            let lines = format!("00-database-short\tA\tB\nFirst\tC\tD\nsecond\tE\tF\n{bad_line}\n");
            let mut index = parse_index(std::io::Cursor::new(lines), true).unwrap();

            assert!(index.load_and_find("second", false, &WORDS_ONLY).is_empty());
            assert_eq!(index.entries.len(), 2);
            assert_eq!(index.entries.headword(1), "First");
        }
    }
}
