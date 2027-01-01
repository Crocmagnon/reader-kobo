//! A dictd index whose headwords are already normalized and sorted by bytes, searched on disk.
//!
//! Its first line says so. The rest is what `Index` holds in memory once loaded, one line per
//! entry: `headword`, offset, size and, when the headword was normalized, the original one.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

use super::errors::DictError;
use super::indexing::{self, within_one_edit, Entry, IndexReader};
use super::Metadata;

const HEADER: &str = "00-database-reader-kobo-sorted\tA\tA";
const DICTFMT: &str = "dictfmt";

pub struct SortedIndex {
    file: File,
    /// Where the entries start, after the header.
    start: u64,
    dictfmt: bool,
}

impl SortedIndex {
    /// Returns `None` if the index at `path` doesn't say it is sorted.
    pub fn open(path: &Path) -> io::Result<Option<SortedIndex>> {
        let file = File::open(path)?;
        let mut line = Vec::new();
        BufReader::new(&file).read_until(b'\n', &mut line)?;
        let Some(flags) = line.strip_prefix(HEADER.as_bytes()) else {
            return Ok(None);
        };
        let dictfmt = flags.trim_ascii() == DICTFMT.as_bytes();
        let start = line.len() as u64;
        Ok(Some(SortedIndex {
            file,
            start,
            dictfmt,
        }))
    }

    fn search(&self, headword: &str) -> Result<Vec<Entry>, DictError> {
        let headword = headword.as_bytes();
        let mut reader = BufReader::new(&self.file);
        let mut line = Vec::new();

        // Every line starting before `low` is before the headword, none starting at or after
        // `high` is.
        let mut low = self.start;
        let mut high = self.file.metadata()?.len();

        while low < high {
            let middle = low + (high - low) / 2;
            // The first line starting at or after `middle`.
            reader.seek(SeekFrom::Start(middle - 1))?;
            line.clear();
            let line_start = middle - 1 + reader.read_until(b'\n', &mut line)? as u64;
            line.clear();
            let length = reader.read_until(b'\n', &mut line)? as u64;
            if line_start >= high {
                high = middle;
            } else if key(&line) < headword {
                low = line_start + length;
            } else {
                high = middle;
            }
        }

        reader.seek(SeekFrom::Start(low))?;
        let mut entries = Vec::new();
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 || key(&line) != headword {
                return Ok(entries);
            }
            entries.push(parse(&line)?);
        }
    }

    fn scan(&self, headword: &str) -> Result<Vec<Entry>, DictError> {
        let mut file = &self.file;
        file.seek(SeekFrom::Start(self.start))?;
        let mut reader = BufReader::with_capacity(1 << 16, file);
        let mut entries = Vec::new();
        let mut line = Vec::new();

        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 {
                return Ok(entries);
            }
            let found = std::str::from_utf8(key(&line))
                .is_ok_and(|candidate| within_one_edit(headword, candidate));
            if found {
                entries.push(parse(&line)?);
            }
        }
    }
}

fn key(line: &[u8]) -> &[u8] {
    line.split(|&b| b == b'\t').next().unwrap_or_default()
}

fn parse(line: &[u8]) -> Result<Entry, DictError> {
    let line = String::from_utf8(line.strip_suffix(b"\n").unwrap_or(line).to_vec())?;
    let (headword, offset, size, original) = indexing::parse_line(&line, 0)?;
    Ok(Entry {
        headword: headword.to_string(),
        offset,
        size,
        original: original.map(String::from),
    })
}

impl IndexReader for SortedIndex {
    fn load_and_find(&mut self, headword: &str, fuzzy: bool, _: &Metadata) -> Vec<Entry> {
        let start = Instant::now();
        let entries = self.find(headword, fuzzy);
        eprintln!(
            "Dictionary index searched on disk in {:.3} s ({}).",
            start.elapsed().as_secs_f32(),
            if fuzzy { "approximate" } else { "exact" }
        );
        entries
    }

    fn find(&self, headword: &str, fuzzy: bool) -> Vec<Entry> {
        let found = if fuzzy {
            self.scan(headword)
        } else {
            self.search(headword)
        };
        found.unwrap_or_else(|e| {
            eprintln!("Can't search dictionary index: {:#}.", e);
            Vec::new()
        })
    }

    fn is_dictfmt(&self) -> bool {
        self.dictfmt
    }

    // An index that has to be loaded is asked for its metadata while its headwords are still as
    // written: a name or a setting that only matches once normalized is not seen.
    fn find_metadata(&self, headword: &str) -> Vec<Entry> {
        let mut entries = self.find(headword, false);
        entries.retain(|entry| self.dictfmt || entry.original.is_none());
        entries
    }
}

fn number(mut n: u64) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut digits = Vec::new();
    loop {
        digits.push(char::from(DIGITS[(n % 64) as usize]));
        n /= 64;
        if n == 0 {
            return digits.into_iter().rev().collect();
        }
    }
}

/// Writes the index at `path` sorted, so that it is searched without being loaded.
pub fn sort_index<P: AsRef<Path>, W: Write>(path: P, output: &mut W) -> Result<(), DictError> {
    if SortedIndex::open(path.as_ref())?.is_some() {
        return Err(DictError::InvalidFileFormat(
            "the index is already sorted".into(),
            None,
        ));
    }
    let (entries, dictfmt) = indexing::parse_index_from_file(path, true)?.into_sorted()?;
    let flags = if dictfmt { DICTFMT } else { "" };
    writeln!(output, "{HEADER}\t{flags}")?;
    for entry in entries.iter() {
        write!(
            output,
            "{}\t{}\t{}",
            entry.headword,
            number(entry.offset),
            number(entry.size)
        )?;
        if let Some(original) = entry.original {
            write!(output, "\t{original}")?;
        }
        writeln!(output)?;
    }
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictionary::{load_dictionary_from_file, Dictionary};

    const HEADWORDS: &[&str] = &[
        "Maison",
        "maison",
        "Maisons",
        "maïs",
        "porte-monnaie",
        "portemonnaie",
        "Zèbre",
        "été",
        "Été",
        "d'abord",
        "aujourd’hui",
        "New York",
        "straße",
        "İstanbul",
        "𜳜",
        "!",
        "?",
        "trailing ",
        "a",
    ];

    fn write(name: &str, contents: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("{name}-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, contents).unwrap();
        path
    }

    // Each entry's definition is its line number, to tell entries sharing a headword apart.
    fn dictionaries(metadata: &[&str]) -> [Dictionary; 2] {
        let mut headwords: Vec<&str> = metadata.iter().chain(HEADWORDS).copied().collect();
        // dictfmt sorts its index, which is then searched as written.
        if metadata.iter().any(|name| name.contains("dictfmt")) {
            headwords.sort_unstable();
        }
        let mut index = String::new();
        let mut content = String::new();
        for (i, headword) in headwords.into_iter().enumerate() {
            let definition = format!("{i:04}");
            index.push_str(&format!(
                "{headword}\t{}\t{}\n",
                number(content.len() as u64),
                number(definition.len() as u64)
            ));
            content.push_str(&definition);
        }
        let index = write("index", &index);
        let content = write("content", &content);
        let mut sorted = Vec::new();
        sort_index(&index, &mut sorted).unwrap();
        let sorted = write("sorted", std::str::from_utf8(&sorted).unwrap());
        let dictionaries =
            [&index, &sorted].map(|index| load_dictionary_from_file(&content, index).unwrap());
        for path in [index, content, sorted] {
            std::fs::remove_file(path).unwrap();
        }
        dictionaries
    }

    #[test]
    fn test_a_sorted_index_gives_the_results_of_the_loaded_one() {
        let dictfmt: &[&str] = &["00databasedictfmt1130", "00databaseshort"];
        let all_chars: &[&str] = &["00-database-allchars", "00-database-short"];
        let case_sensitive: &[&str] = &[
            "00-database-allchars",
            "00-database-case-sensitive",
            "00-database-short",
        ];
        for metadata in [
            &["00-database-short"],
            dictfmt,
            all_chars,
            case_sensitive,
            &[],
        ] {
            let [mut loaded, mut sorted] = dictionaries(metadata);
            assert_eq!(
                loaded.short_name().ok(),
                sorted.short_name().ok(),
                "{metadata:?}"
            );
            let others = [
                "",
                "0",
                "maisom",
                "ete",
                "zzz",
                "zebre",
                "l'été",
                "L’Été",
                "d’abord",
                "abord",
                "Trailing",
                "istanbul",
                "portemonaie",
                "~",
                "あ",
            ];
            for word in HEADWORDS.iter().chain(&others) {
                for word in [word.to_string(), word.to_uppercase()] {
                    for fuzzy in [false, true] {
                        assert_eq!(
                            sorted.lookup(&word, fuzzy).unwrap(),
                            loaded.lookup(&word, fuzzy).unwrap(),
                            "{word:?}, fuzzy: {fuzzy}, {metadata:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_a_sorted_index_is_not_read_whole() {
        let mut lines = format!("{HEADER}\t\n");
        for i in 0..5000 {
            lines.push_str(&format!("word{i:04}\tB\tC\n"));
        }
        lines.push_str("zzz not an entry\n");
        let path = write("sorted", &lines);
        let index = SortedIndex::open(&path).unwrap().unwrap();
        std::fs::remove_file(path).unwrap();

        for word in ["word0000", "word2500", "word4999"] {
            assert_eq!(index.find(word, false).len(), 1, "{word}");
        }
        assert!(index.find("word5000", false).is_empty());
        assert!(index.find("a", false).is_empty());
    }

    #[test]
    fn test_an_index_that_is_not_sorted_is_left_to_be_loaded() {
        let path = write("index", "00-database-short\tA\tB\nword\tB\tC\n");
        assert!(SortedIndex::open(&path).unwrap().is_none());
        let mut sorted = Vec::new();
        sort_index(&path, &mut sorted).unwrap();
        std::fs::write(&path, sorted).unwrap();
        assert!(sort_index(&path, &mut Vec::new()).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
