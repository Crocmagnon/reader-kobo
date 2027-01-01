use anyhow::{Context, Error};
use entities::ENTITIES;
use rustc_hash::FxHashMap;
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;
use std::char;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, Metadata};
use std::io::{self, BufReader, Write};
use std::num::ParseIntError;
use std::ops::{Deref, DerefMut};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::SystemTime;

pub trait MutexExt<T: ?Sized> {
    /// `lock` for the locks whose holders do not panic: the release build aborts on a panic, so
    /// it never sees a poisoned lock, and a test goes on panicking.
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T: ?Sized> MutexExt<T> for Mutex<T> {
    #[track_caller]
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock()
            .expect("lock poisoned by a panic in another thread")
    }
}

pub static CHARACTER_ENTITIES: LazyLock<FxHashMap<&'static str, &'static str>> =
    LazyLock::new(|| {
        let mut m = FxHashMap::default();
        for e in ENTITIES.iter() {
            m.insert(e.entity, e.characters);
        }
        m
    });

pub fn decode_entities(text: &str) -> Cow<'_, str> {
    if text.find('&').is_none() {
        return Cow::Borrowed(text);
    }

    let mut cursor = text;
    let mut buf = String::with_capacity(text.len());

    while let Some(start_index) = cursor.find('&') {
        buf.push_str(&cursor[..start_index]);
        cursor = &cursor[start_index..];
        if let Some(end_index) = cursor.find(';') {
            if let Some(repl) = CHARACTER_ENTITIES.get(&cursor[..=end_index]) {
                buf.push_str(repl);
            } else if cursor[1..].starts_with('#') {
                let radix = if cursor[2..].starts_with('x') { 16 } else { 10 };
                let drift_index = 2 + radix as usize / 16;
                if let Some(ch) = u32::from_str_radix(&cursor[drift_index..end_index], radix)
                    .ok()
                    .and_then(char::from_u32)
                {
                    buf.push(ch);
                } else {
                    buf.push_str(&cursor[..=end_index]);
                }
            } else {
                buf.push_str(&cursor[..=end_index]);
            }
            cursor = &cursor[end_index + 1..];
        } else {
            break;
        }
    }

    buf.push_str(cursor);
    Cow::Owned(buf)
}

pub fn load_json<T, P: AsRef<Path>>(path: P) -> Result<T, Error>
where
    for<'a> T: Deserialize<'a>,
{
    let file = File::open(path.as_ref())
        .with_context(|| format!("can't open file {}", path.as_ref().display()))?;
    let reader = BufReader::new(file);
    serde_json::from_reader(reader)
        .with_context(|| format!("can't parse JSON from {}", path.as_ref().display()))
        .map_err(Into::into)
}

/// `path` with `suffix` appended to its name.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

/// Writes to a synced temporary file then renames it over `path`: a power cut or a full disk
/// leaves the old content whole.
pub fn write_atomic<P: AsRef<Path>>(path: P, bytes: &[u8]) -> io::Result<()> {
    let tmp = sibling(path.as_ref(), ".tmp");
    let write = || -> io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path.as_ref())
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Loads `path` with `parse`. A content that `parse` refuses is moved aside, for the next save
/// not to write over it: the inner error holds its new path. An outer error means the file is
/// still in place and must not be replaced. With `keep`, refused content is such an error.
pub fn load_or_set_aside<T, E: fmt::Display>(
    path: &Path,
    keep: bool,
    parse: impl FnOnce(&[u8]) -> Result<T, E>,
) -> io::Result<Result<T, PathBuf>> {
    let bytes = fs::read(path)?;
    match parse(&bytes) {
        Ok(value) => Ok(Ok(value)),
        Err(e) if keep => {
            let message =
                format!("unreadable content, kept in place while an update is on trial: {e:#}");
            Err(io::Error::new(io::ErrorKind::InvalidData, message))
        }
        Err(e) => {
            eprintln!("Unreadable file {} ({e:#}).", path.display());
            set_aside(path).map(Err)
        }
    }
}

/// Moves `path` to the first of `<name>.bad`, `<name>.bad.1`… that is free, and returns it.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let mut bad = sibling(path, ".bad");
    let mut n = 0;
    while bad.exists() {
        n += 1;
        bad = sibling(path, &format!(".bad.{n}"));
    }
    fs::rename(path, &bad)?;
    eprintln!("Moved {} to {}.", path.display(), bad.display());
    Ok(bad)
}

pub fn save_json<T, P: AsRef<Path>>(data: &T, path: P) -> Result<(), Error>
where
    T: Serialize,
{
    let bytes = serde_json::to_vec_pretty(data)
        .with_context(|| format!("can't serialize to JSON file {}", path.as_ref().display()))?;
    write_atomic(path.as_ref(), &bytes)
        .with_context(|| format!("can't write to file {}", path.as_ref().display()))
}

pub fn save_toml<T, P: AsRef<Path>>(data: &T, path: P) -> Result<(), Error>
where
    T: Serialize,
{
    let s = toml::to_string(data).context("can't convert to TOML format")?;
    write_atomic(path.as_ref(), s.as_bytes())
        .with_context(|| format!("can't write to file {}", path.as_ref().display()))
}

pub fn trim_non_alphanumeric(text: &str) -> String {
    text.trim_matches(|c: char| !c.is_alphanumeric())
        .to_string()
}

pub fn first_n_words(text: &str, n: usize) -> String {
    text.split_whitespace()
        .take(n)
        .collect::<Vec<&str>>()
        .join(" ")
}

pub trait Fingerprint {
    fn fingerprint(&self, epoch: SystemTime) -> io::Result<Fp>;
}

impl Fingerprint for Metadata {
    fn fingerprint(&self, epoch: SystemTime) -> io::Result<Fp> {
        let m = self
            .modified()?
            .duration_since(epoch)
            .map_or_else(|e| e.duration().as_secs(), |v| v.as_secs());
        Ok(Fp(m.rotate_left(32) ^ self.len()))
    }
}

#[derive(Debug, Copy, Clone, Hash, Eq, PartialEq)]
pub struct Fp(u64);

impl Deref for Fp {
    type Target = u64;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Fp {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl FromStr for Fp {
    type Err = ParseIntError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        u64::from_str_radix(s, 16).map(Fp)
    }
}

impl fmt::Display for Fp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016X}", self.0)
    }
}

impl Serialize for Fp {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

struct FpVisitor;

impl<'de> Visitor<'de> for FpVisitor {
    type Value = Fp;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a string")
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Self::Value::from_str(value)
            .map_err(|e| E::custom(format!("can't parse fingerprint: {}", e)))
    }
}

impl<'de> Deserialize<'de> for Fp {
    fn deserialize<D>(deserializer: D) -> Result<Fp, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_str(FpVisitor)
    }
}

pub trait Normalize: ToOwned {
    fn normalize(&self) -> Self::Owned;
}

impl Normalize for Path {
    fn normalize(&self) -> PathBuf {
        let mut result = PathBuf::default();

        for c in self.components() {
            match c {
                Component::ParentDir => {
                    result.pop();
                }
                Component::CurDir => (),
                _ => result.push(c),
            }
        }

        result
    }
}

pub trait AsciiExtension {
    fn to_alphabetic_digit(self) -> Option<u32>;
}

impl AsciiExtension for char {
    fn to_alphabetic_digit(self) -> Option<u32> {
        if self.is_ascii_uppercase() {
            Some(self as u32 - 65)
        } else {
            None
        }
    }
}

pub mod datetime_format {
    use jiff::civil::DateTime;
    use serde::{self, Deserialize, Deserializer, Serializer};

    pub const FORMAT: &str = "%Y-%m-%d %H:%M:%S";

    pub fn serialize<S>(date: &DateTime, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let s = format!("{}", date.strftime(FORMAT));
        serializer.serialize_str(&s)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<DateTime, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        DateTime::strptime(FORMAT, &s).map_err(serde::de::Error::custom)
    }
}

// A book's language comes from its metadata as written by its publisher: `fr-FR`, `en-us`, but
// also ISO 639-2 codes (`fra`, `eng`) or names (`French`). Dictionaries are tied to languages
// with IETF tags (`fr`, `en-US`), and so are hyphenation patterns.
pub fn primary_language(tag: &str) -> String {
    let primary = tag
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    match primary.as_str() {
        "fra" | "fre" | "french" | "français" | "francais" => "fr".to_string(),
        "eng" | "english" | "anglais" => "en".to_string(),
        _ => primary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_hub::test_support::TempDir;

    #[test]
    fn test_entities() {
        assert_eq!(decode_entities("a &amp b"), "a &amp b");
        assert_eq!(decode_entities("a &zZz; b"), "a &zZz; b");
        assert_eq!(decode_entities("a &amp; b"), "a & b");
        assert_eq!(decode_entities("a &#x003E; b"), "a > b");
        assert_eq!(decode_entities("a &#38; b"), "a & b");
        assert_eq!(decode_entities("a &lt; b &gt; c"), "a < b > c");
    }

    /// Fails once its first element is written.
    struct Halfway;

    impl Serialize for Halfway {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::{Error, SerializeSeq};
            let mut seq = serializer.serialize_seq(None)?;
            seq.serialize_element(&"x".repeat(10_000))?;
            Err(S::Error::custom("cut"))
        }
    }

    #[test]
    fn failed_serialization_keeps_the_old_file() {
        let dir = TempDir::new("save-halfway");
        let path = dir.join("state.json");
        fs::write(&path, "old").unwrap();
        assert!(save_json(&Halfway, &path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    }

    #[test]
    fn full_disk_keeps_the_old_file() {
        let dir = TempDir::new("save-full");
        for name in ["state.json", "Settings.toml"] {
            let path = dir.join(name);
            let tmp = dir.join(format!("{name}.tmp"));
            fs::write(&path, "old").unwrap();
            std::os::unix::fs::symlink("/dev/full", &tmp).unwrap();
            let data = std::collections::BTreeMap::from([("key", "value")]);
            let saved = if name == "state.json" {
                save_json(&data, &path)
            } else {
                save_toml(&data, &path)
            };
            assert!(saved.is_err(), "{name}: the full disk went unnoticed");
            assert_eq!(fs::read_to_string(&path).unwrap(), "old");
            assert!(
                fs::symlink_metadata(&tmp).is_err(),
                "{name}: the temporary file stayed"
            );
        }
    }
}
