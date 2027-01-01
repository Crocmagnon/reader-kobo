use crate::document::epub::cache::remove_book_cache;
use crate::document::file_kind;
use crate::helpers::{
    load_or_set_aside, save_json, set_aside, write_atomic, Fingerprint, Fp, IsHidden,
};
use crate::metadata::{extract_metadata_from_document, sort, sorter};
use crate::metadata::{BookQuery, FileInfo, Info, ReaderInfo, SimpleStatus, SortMethod};
use crate::reader_hub::ui::on_trial;
use crate::settings::ImportSettings;
use anyhow::{bail, format_err, Error};
use chrono::Local;
use fxhash::{FxBuildHasher, FxHashMap, FxHashSet};
use indexmap::IndexMap;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::io::{Error as IoError, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use walkdir::WalkDir;

pub const METADATA_FILENAME: &str = ".metadata.json";
pub const FAT32_EPOCH_FILENAME: &str = ".fat32-epoch";
pub const READING_STATES_DIRNAME: &str = ".reading-states";
pub const LAYOUT_CACHE_DIRNAME: &str = ".layout-cache";
pub const THUMBNAIL_PREVIEWS_DIRNAME: &str = ".thumbnail-cache";
/// The directory last shown, relative to the library.
pub const CURRENT_DIRECTORY_FILENAME: &str = ".current-directory";

/// Libraries are loaded from many places, the sync's included: the main loop asks here.
static LIST_SET_ASIDE: Mutex<Option<String>> = Mutex::new(None);

/// The new name of the last list of books set aside as unreadable since the last call.
pub fn take_list_set_aside() -> Option<String> {
    LIST_SET_ASIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

/// An unreadable state stays in place, to tell across restarts that the book is not new: `flush`
/// sets it aside before writing another one.
fn load_reading_state(path: &Path) -> Result<ReaderInfo, IoError> {
    serde_json::from_slice(&fs::read(path)?).map_err(|e| IoError::new(ErrorKind::InvalidData, e))
}

/// A power cut between the two renames of `flush` leaves the new state as `<fp>.json.new` only.
fn recover_reading_state(new: &Path) {
    let current = new.with_extension("");
    if new.extension() == Some("new".as_ref())
        && !current.exists()
        && load_reading_state(new).is_ok()
    {
        if let Err(e) = fs::rename(new, &current) {
            eprintln!("Can't take back reading state {}: {e}.", new.display());
        }
    }
}

/// Whether the error says the file is no longer there, `NotADirectory` being what remains of a folder
/// replaced by a file. Anything else may hide a book still on the disk.
fn is_gone(e: &IoError) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

pub struct Library {
    pub home: PathBuf,
    pub db: IndexMap<Fp, Info, FxBuildHasher>,
    pub paths: FxHashMap<PathBuf, Fp>,
    pub modified_reading_states: FxHashSet<Fp>,
    /// Reading states that are on disk but could not be read: never written over.
    unread_states: FxHashSet<Fp>,
    pub has_db_changed: bool,
    pub fat32_epoch: SystemTime,
    pub sort_method: SortMethod,
    pub reverse_order: bool,
    virtual_dirs: Option<VirtualDirs>,
}

/// Server-defined libraries shown as directories under `home`, over files stored flat.
#[derive(Debug, Clone, Default)]
pub struct VirtualDirs {
    /// (relative directory path, relative paths of its documents in rank order), in display
    /// order. A directory is `<library>` or `<group>/<library>`.
    pub order: Vec<(PathBuf, Vec<PathBuf>)>,
}

impl Library {
    pub fn new<P: AsRef<Path>>(home: P) -> Result<Self, Error> {
        if let Err(e) = fs::create_dir(&home) {
            if e.kind() != ErrorKind::AlreadyExists {
                bail!(e);
            }
        }

        let path = home.as_ref().join(METADATA_FILENAME);
        let mut db = match load_or_set_aside(&path, on_trial(), |bytes| {
            serde_json::from_slice::<IndexMap<Fp, Info, FxBuildHasher>>(bytes)
        }) {
            Ok(Ok(v)) => v,
            Ok(Err(bad)) => {
                let name = bad
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                *LIST_SET_ASIDE.lock().unwrap_or_else(|e| e.into_inner()) = Some(name);
                IndexMap::default()
            }
            Err(e) if e.kind() == ErrorKind::NotFound => IndexMap::default(),
            Err(e) => bail!(Error::new(e).context(format!("can't load {}", path.display()))),
        };

        let mut unread_states = FxHashSet::default();

        let path = home.as_ref().join(READING_STATES_DIRNAME);
        if let Err(e) = fs::create_dir(&path) {
            if e.kind() != ErrorKind::AlreadyExists {
                bail!(e);
            }
        }

        for entry in fs::read_dir(&path)? {
            recover_reading_state(&entry?.path());
        }

        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let path = entry.path();
            if let Some(fp) = path
                .file_stem()
                .and_then(|v| v.to_str())
                .and_then(|v| Fp::from_str(v).ok())
            {
                match load_reading_state(&path) {
                    Ok(reader_info) => {
                        if let Some(info) = db.get_mut(&fp) {
                            info.reader = Some(reader_info);
                        } else {
                            eprintln!("Unknown fingerprint: {}.", fp);
                        }
                    }
                    Err(e) => {
                        eprintln!("Can't read reading state {}: {e}.", path.display());
                        unread_states.insert(fp);
                    }
                }
            }
        }

        let path = home.as_ref().join(THUMBNAIL_PREVIEWS_DIRNAME);
        if !path.exists() {
            fs::create_dir(&path).ok();
        }

        let paths = db
            .iter()
            .map(|(fp, info)| (info.file.path.clone(), *fp))
            .collect();

        let path = home.as_ref().join(FAT32_EPOCH_FILENAME);
        if !path.exists() {
            let file = File::create(&path)?;
            file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(315_532_800))?;
        }

        let fat32_epoch = path.metadata()?.modified()?;

        let sort_method = SortMethod::Opened;

        Ok(Library {
            home: home.as_ref().to_path_buf(),
            db,
            paths,
            modified_reading_states: FxHashSet::default(),
            unread_states,
            has_db_changed: false,
            fat32_epoch,
            sort_method,
            reverse_order: sort_method.reverse_order(),
            virtual_dirs: None,
        })
    }

    pub fn set_virtual_dirs(&mut self, dirs: Option<VirtualDirs>) {
        self.virtual_dirs = dirs;
    }

    /// Position of `dir` in the server's order: the first library at or under it. `None`
    /// without virtual directories, or when no library is there.
    pub fn dir_rank(&self, dir: &Path) -> Option<usize> {
        let vd = self.virtual_dirs.as_ref()?;
        let relat = dir.strip_prefix(&self.home).unwrap_or(dir);
        vd.order.iter().position(|(d, _)| d.starts_with(relat))
    }

    /// `list` with virtual directories: a directory holds the next components of the
    /// libraries under it, and every document of the libraries in or under it once (first
    /// library, then rank). So `home` holds every document once, `home/<group>` the union of
    /// its libraries, and `home/<library>` that library's documents in rank order. Nothing
    /// else exists.
    fn list_virtual(
        &self,
        vd: &VirtualDirs,
        prefix: &Path,
        query: Option<&BookQuery>,
        skip_files: bool,
    ) -> (Vec<Info>, BTreeSet<PathBuf>) {
        let relat = prefix.strip_prefix(&self.home).unwrap_or(prefix);
        let (mut dirs, mut files) = (BTreeSet::new(), Vec::new());
        for (dir, _) in &vd.order {
            if let Some(next) = dir
                .strip_prefix(relat)
                .ok()
                .and_then(|rest| rest.components().next())
            {
                dirs.insert(prefix.join(next));
            }
        }
        if skip_files {
            return (files, dirs);
        }
        let mut seen = FxHashSet::default();
        for (_, paths) in vd.order.iter().filter(|(dir, _)| dir.starts_with(relat)) {
            for path in paths {
                if !seen.insert(path) {
                    continue;
                }
                if let Some(info) = self.paths.get(path).and_then(|fp| self.db.get(fp)) {
                    if query.map_or(true, |q| q.is_match(info)) {
                        files.push(info.clone());
                    }
                }
            }
        }
        if self.sort_method != SortMethod::Rank {
            sort(&mut files, self.sort_method, self.reverse_order);
        } else if self.reverse_order {
            files.reverse();
        }
        (files, dirs)
    }

    /// The directory to show for `dir`: the first of it, its parents and `home` that has a
    /// document, downloaded or not. When none has one, the first that still exists.
    pub fn fallback_dir(&self, dir: &Path) -> PathBuf {
        let up = || dir.ancestors().take_while(|d| d.starts_with(&self.home));
        let found = match &self.virtual_dirs {
            Some(vd) => {
                let under = |dir: &Path| {
                    let relat = dir.strip_prefix(&self.home).unwrap_or(dir).to_path_buf();
                    vd.order.iter().filter(move |(d, _)| d.starts_with(&relat))
                };
                up().find(|d| under(d).any(|(_, documents)| !documents.is_empty()))
                    .or_else(|| up().find(|d| under(d).next().is_some()))
            }
            None => up().find(|d| d.is_dir()),
        };
        found.unwrap_or(&self.home).to_path_buf()
    }

    /// Written at once: a crash or a power cut saves nothing on its way out.
    pub fn remember_dir(&self, dir: &Path) {
        let relat = dir.strip_prefix(&self.home).unwrap_or(Path::new(""));
        let path = self.home.join(CURRENT_DIRECTORY_FILENAME);
        if let Err(e) = write_atomic(&path, relat.as_os_str().as_bytes()) {
            eprintln!("Can't write {}: {e}.", path.display());
        }
    }

    /// The directory to show when the library is loaded. Set the virtual directories first.
    pub fn remembered_dir(&self) -> PathBuf {
        let relat = fs::read(self.home.join(CURRENT_DIRECTORY_FILENAME)).unwrap_or_default();
        if relat.is_empty() {
            return self.home.clone();
        }
        self.fallback_dir(&self.home.join(OsStr::from_bytes(&relat)))
    }

    /// Get the current metadata for a book.
    pub fn book(&self, path: &Path) -> Option<Info> {
        use std::path::Component;
        if !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
            || !self.home.join(path).is_file()
        {
            return None;
        }

        self.paths.get(path).and_then(|fp| self.db.get(fp)).cloned()
    }

    /// Get the current metadata for a previously opened book.
    pub fn resume_book(&self, path: &Path) -> Option<Info> {
        self.book(path).filter(|info| info.reading().is_some())
    }

    pub fn list<P: AsRef<Path>>(
        &self,
        prefix: P,
        query: Option<&BookQuery>,
        skip_files: bool,
    ) -> (Vec<Info>, BTreeSet<PathBuf>) {
        if let Some(vd) = &self.virtual_dirs {
            return self.list_virtual(vd, prefix.as_ref(), query, skip_files);
        }
        let mut dirs = BTreeSet::new();
        let mut files = Vec::new();

        let relat_prefix = prefix
            .as_ref()
            .strip_prefix(&self.home)
            .unwrap_or_else(|_| prefix.as_ref());
        for (_, info) in self.db.iter() {
            if let Ok(relat) = info.file.path.strip_prefix(relat_prefix) {
                let mut compos = relat.components();
                let mut first = compos.next();
                // `first` is a file.
                if compos.next().is_none() {
                    first = None;
                }
                if let Some(child) = first {
                    dirs.insert(prefix.as_ref().join(child.as_os_str()));
                }
                if skip_files {
                    continue;
                }
                if query.map_or(true, |q| q.is_match(info)) {
                    files.push(info.clone());
                }
            }
        }

        (files, dirs)
    }

    pub fn import(&mut self, settings: &ImportSettings) {
        for entry in WalkDir::new(&self.home)
            .min_depth(1)
            .into_iter()
            .filter_entry(|e| !e.is_hidden())
        {
            if entry.is_err() {
                continue;
            }

            let entry = entry.unwrap();
            if entry.file_type().is_dir() {
                continue;
            }

            let path = entry.path();
            let relat = path.strip_prefix(&self.home).unwrap_or(path);
            let Ok((md, fp)) = entry
                .metadata()
                .map_err(IoError::from)
                .and_then(|md| md.fingerprint(self.fat32_epoch).map(|fp| (md, fp)))
            else {
                continue;
            };
            let fp = self.distinct_fingerprint(relat, fp);

            // The fp is know: update the path if it changed.
            if self.db.contains_key(&fp) {
                if relat != self.db[&fp].file.path {
                    println!(
                        "Update path for {}: {} → {}.",
                        fp,
                        self.db[&fp].file.path.display(),
                        relat.display()
                    );
                    self.paths.remove(&self.db[&fp].file.path);
                    self.paths.insert(relat.to_path_buf(), fp);
                    self.db[&fp].file.path = relat.to_path_buf();
                    self.has_db_changed = true;
                }
            // The path is known: update the fp.
            } else if let Some(fp2) = self.paths.get(relat).cloned() {
                println!(
                    "Update fingerprint for {}: {} → {}.",
                    relat.display(),
                    fp2,
                    fp
                );
                let mut info = self.db.swap_remove(&fp2).unwrap();
                if settings.sync_metadata && settings.metadata_kinds.contains(&info.file.kind) {
                    extract_metadata_from_document(&self.home, &mut info);
                }
                // The new file may have a state of its own, newer than a list that is behind.
                let rp1 = self.reading_state_path(fp2);
                let rp2 = self.reading_state_path(fp);
                if rp2.exists() {
                    info.reader = self.saved_reading_state(fp);
                } else {
                    fs::rename(rp1, rp2).ok();
                    self.rekey_unread(fp2, fp);
                }
                self.db.insert(fp, info);
                self.db[&fp].file.size = md.len();
                self.paths.insert(relat.to_path_buf(), fp);
                let tpp = self.thumbnail_preview_path(fp2);
                if tpp.exists() {
                    fs::remove_file(tpp).ok();
                }
                self.has_db_changed = true;
            } else {
                let fp1 = self
                    .fat32_epoch
                    .checked_sub(Duration::from_secs(1))
                    .and_then(|epoch| md.fingerprint(epoch).ok())
                    .unwrap_or(fp);
                let fp2 = self
                    .fat32_epoch
                    .checked_add(Duration::from_secs(1))
                    .and_then(|epoch| md.fingerprint(epoch).ok())
                    .unwrap_or(fp);

                let nfp = [fp1, fp2].into_iter().find(|nfp| {
                    *nfp != fp && self.db.contains_key(nfp) && !self.is_held_by_another(*nfp, relat)
                });

                // On a FAT32 file system, the modification time has a two-second precision.
                // This might be the reason why the modification time of a file can sometimes
                // drift by one second, when the file is created within an operating system
                // and moved within another.
                if let Some(nfp) = nfp {
                    println!(
                        "Update fingerprint for {}: {} → {}.",
                        self.db[&nfp].file.path.display(),
                        nfp,
                        fp
                    );
                    let info = self.db.swap_remove(&nfp).unwrap();
                    self.db.insert(fp, info);
                    let rp1 = self.reading_state_path(nfp);
                    let rp2 = self.reading_state_path(fp);
                    fs::rename(rp1, rp2).ok();
                    self.rekey_unread(nfp, fp);
                    let tp1 = self.thumbnail_preview_path(nfp);
                    let tp2 = self.thumbnail_preview_path(fp);
                    fs::rename(tp1, tp2).ok();
                    if relat != self.db[&fp].file.path {
                        println!(
                            "Update path for {}: {} → {}.",
                            fp,
                            self.db[&fp].file.path.display(),
                            relat.display()
                        );
                        self.paths.remove(&self.db[&fp].file.path);
                        self.paths.insert(relat.to_path_buf(), fp);
                        self.db[&fp].file.path = relat.to_path_buf();
                    }
                // We found a new file: add it to the db.
                } else {
                    let kind = file_kind(&path).unwrap_or_default();
                    if kind != "epub" {
                        continue;
                    }
                    println!("Add new entry: {}, {}.", fp, relat.display());
                    let size = md.len();
                    let file = FileInfo {
                        path: relat.to_path_buf(),
                        kind,
                        size,
                    };
                    let mut info = Info {
                        file,
                        ..Default::default()
                    };
                    if settings.metadata_kinds.contains(&info.file.kind) {
                        extract_metadata_from_document(&self.home, &mut info);
                    }
                    info.reader = self.saved_reading_state(fp);
                    self.db.insert(fp, info);
                    self.paths.insert(relat.to_path_buf(), fp);
                }

                self.has_db_changed = true;
            }
        }

        let home = &self.home;
        let mut removed = Vec::new();

        self.db.retain(|fp, info| {
            let path = home.join(&info.file.path);
            // A book that can't be examined is not a removed one: its state would go with it.
            if path.metadata().is_err_and(|e| is_gone(&e)) {
                println!("Remove entry: {}, {}.", fp, info.file.path.display());
                removed.push(*fp);
                false
            } else {
                true
            }
        });

        if !removed.is_empty() {
            self.has_db_changed = true;
            let db = &self.db;
            self.paths.retain(|_, fp| db.contains_key(fp));
            self.modified_reading_states
                .retain(|fp| db.contains_key(fp));

            // Other states may be those of books left out of the list, still on the disk.
            for fp in removed {
                self.erase_reading_state(fp).ok();
                fs::remove_file(self.thumbnail_preview_path(fp)).ok();
            }
        }
    }

    /// Whether `fp` is the fingerprint of another file than the one at `relat`, still on disk.
    fn is_held_by_another(&self, fp: Fp, relat: &Path) -> bool {
        self.db.get(&fp).is_some_and(|info| {
            info.file.path != relat
                && self
                    .is_another_file(fp, &info.file.path, relat)
                    .unwrap_or(false)
        })
    }

    /// Whether `known` has the fingerprint `fp` and is not the file at `relat` under another
    /// name: FAT32 ignores the case, a file renamed from `a` to `A` is still found at `a`.
    fn is_another_file(&self, fp: Fp, known: &Path, relat: &Path) -> Result<bool, IoError> {
        // Both stay open for the comparison: FAT32 has no inode numbers, Linux makes them up
        // for as long as a file is in use.
        let (known, new) = (
            File::open(self.home.join(known))?,
            File::open(self.home.join(relat))?,
        );
        let (known, new) = (known.metadata()?, new.metadata()?);
        Ok(known.fingerprint(self.fat32_epoch)? == fp
            && (known.dev(), known.ino()) != (new.dev(), new.ino()))
    }

    /// The fingerprint of the file at `relat`, `fp`, unless another file has the same one: two
    /// files of the same size written in the same second. The file's modification time is then
    /// moved forward until its fingerprint is its own.
    fn distinct_fingerprint(&self, relat: &Path, fp: Fp) -> Fp {
        let mut current = fp;
        while self.is_held_by_another(current, relat) {
            match self.postpone(relat) {
                Ok(next) if next != current => current = next,
                result => {
                    eprintln!(
                        "Can't tell {} from {}, both {}: {:?}.",
                        relat.display(),
                        self.db[&current].file.path.display(),
                        current,
                        result
                    );
                    return current;
                }
            }
        }
        if current != fp {
            println!(
                "Same fingerprint for {} and {}: {} → {} for the former.",
                relat.display(),
                self.db[&fp].file.path.display(),
                fp,
                current
            );
        }
        current
    }

    /// Moves the modification time of the file at `relat` forward by the precision of FAT32, and
    /// returns its new fingerprint.
    fn postpone(&self, relat: &Path) -> Result<Fp, IoError> {
        let file = File::open(self.home.join(relat))?;
        file.set_modified(file.metadata()?.modified()? + Duration::from_secs(2))?;
        file.metadata()?.fingerprint(self.fat32_epoch)
    }

    pub fn add_document(&mut self, mut info: Info) {
        let path = self.home.join(&info.file.path);
        let Some(mut fp) = path
            .metadata()
            .ok()
            .and_then(|md| md.fingerprint(self.fat32_epoch).ok())
        else {
            eprintln!("Can't add {}: it can't be examined.", path.display());
            return;
        };
        fp = self.distinct_fingerprint(&info.file.path, fp);

        if info.reader.is_some() {
            self.modified_reading_states.insert(fp);
        }

        if info.reader.is_none() {
            info.reader = self.saved_reading_state(fp);
        }
        self.paths.insert(info.file.path.clone(), fp);
        self.db.insert(fp, info);
        self.has_db_changed = true;
    }

    fn rekey_unread(&mut self, from: Fp, to: Fp) {
        if self.unread_states.remove(&from) {
            self.unread_states.insert(to);
        }
    }

    /// The state saved for a book entering the list: it outlives a list set aside.
    fn saved_reading_state(&mut self, fp: Fp) -> Option<ReaderInfo> {
        let path = self.reading_state_path(fp);
        match load_reading_state(&path) {
            Ok(reader_info) => Some(reader_info),
            Err(e) => {
                if e.kind() != ErrorKind::NotFound {
                    eprintln!("Can't read reading state {}: {e}.", path.display());
                    self.unread_states.insert(fp);
                }
                None
            }
        }
    }

    /// An unread state may hold what nothing else does: it is set aside, not erased.
    fn erase_reading_state(&mut self, fp: Fp) -> io::Result<()> {
        let path = self.reading_state_path(fp);
        if path.exists() {
            if self.unread_states.contains(&fp) {
                set_aside(&path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
        // Left by a failed write: it would be taken back at the next load.
        fs::remove_file(self.reading_state_path(fp).with_extension("json.new")).ok();
        self.unread_states.remove(&fp);
        Ok(())
    }

    /// Whether the reading state of the book at `path` still has to be written.
    pub fn has_unsaved_state<P: AsRef<Path>>(&self, path: P) -> bool {
        self.paths
            .get(path.as_ref())
            .is_some_and(|fp| self.modified_reading_states.contains(fp))
    }

    pub fn has_unread_states(&self) -> bool {
        !self.unread_states.is_empty()
    }

    /// Whether the book at `path` looks new only because its reading state can't be read.
    pub fn state_lost<P: AsRef<Path>>(&self, path: P) -> bool {
        self.paths.get(path.as_ref()).is_some_and(|fp| {
            self.unread_states.contains(fp)
                && self.db.get(fp).is_some_and(|info| info.reader.is_none())
        })
    }

    /// Before the book at `from` gives way to the one at `to`: its unreadable state moves along,
    /// or aside if `to` has one of its own, instead of being erased with it.
    pub fn hand_over_unread_state<P: AsRef<Path>>(&mut self, from: P, to: P) {
        let (Some(&from), Some(&to)) = (self.paths.get(from.as_ref()), self.paths.get(to.as_ref()))
        else {
            return;
        };
        if !self.unread_states.contains(&from) {
            return;
        }
        let path = self.reading_state_path(from);
        let free = self.db.get(&to).is_some_and(|info| info.reader.is_none())
            && !self.reading_state_path(to).exists();
        let moved = if free {
            fs::rename(&path, self.reading_state_path(to)).map(|()| self.rekey_unread(from, to))
        } else {
            set_aside(&path).map(drop)
        };
        if let Err(e) = moved {
            eprintln!("Can't keep the unread reading state {from}: {e}.");
        }
    }

    pub fn rename<P: AsRef<Path>>(&mut self, path: P, file_name: &str) -> Result<(), Error> {
        let src = self.home.join(path.as_ref());

        let fp = self
            .paths
            .remove(path.as_ref())
            .or_else(|| {
                src.metadata()
                    .ok()
                    .and_then(|md| md.fingerprint(self.fat32_epoch).ok())
            })
            .ok_or_else(|| format_err!("can't get fingerprint of {}", path.as_ref().display()))?;

        let mut dest = src.clone();
        dest.set_file_name(file_name);
        fs::rename(&src, &dest)?;
        self.remove_layout_cache(&src);

        let new_path = dest.strip_prefix(&self.home)?;
        self.paths.insert(new_path.to_path_buf(), fp);
        if let Some(info) = self.db.get_mut(&fp) {
            info.file.path = new_path.to_path_buf();
            self.has_db_changed = true;
        }

        Ok(())
    }

    pub fn remove<P: AsRef<Path>>(&mut self, path: P) -> Result<(), Error> {
        let full_path = self.home.join(path.as_ref());

        let fp = self
            .paths
            .get(path.as_ref())
            .cloned()
            .or_else(|| {
                full_path
                    .metadata()
                    .ok()
                    .and_then(|md| md.fingerprint(self.fat32_epoch).ok())
            })
            .ok_or_else(|| format_err!("can't get fingerprint of {}", path.as_ref().display()))?;

        match fs::remove_file(&full_path) {
            Err(e) if !is_gone(&e) => return Err(e.into()),
            _ => (),
        }
        self.remove_layout_cache(&full_path);

        if let Some(parent) = full_path.parent() {
            if parent != self.home {
                fs::remove_dir(parent).ok();
            }
        }

        self.erase_reading_state(fp)?;

        let tpp = self.thumbnail_preview_path(fp);
        if tpp.exists() {
            fs::remove_file(tpp)?;
        }

        self.paths.remove(path.as_ref());
        if self.db.shift_remove(&fp).is_some() {
            self.has_db_changed = true;
        }

        self.modified_reading_states.remove(&fp);

        Ok(())
    }

    pub fn sort(&mut self, sort_method: SortMethod, reverse_order: bool) {
        self.sort_method = sort_method;
        self.reverse_order = reverse_order;

        let sort_fn = sorter(sort_method);

        if reverse_order {
            self.db.sort_by(|_, a, _, b| sort_fn(a, b).reverse());
        } else {
            self.db.sort_by(|_, a, _, b| sort_fn(a, b));
        }
    }

    /// The fingerprint of the book at `path`, from the list or else from the file, if still there.
    fn known_fingerprint(&self, path: &Path) -> Option<Fp> {
        let fp = self.paths.get(path).cloned().or_else(|| {
            self.home
                .join(path)
                .metadata()
                .ok()
                .and_then(|md| md.fingerprint(self.fat32_epoch).ok())
        });
        if fp.is_none() {
            eprintln!("No such book: {}.", path.display());
        }
        fp
    }

    pub fn sync_reader_info<P: AsRef<Path>>(&mut self, path: P, reader: &ReaderInfo) {
        let Some(fp) = self.known_fingerprint(path.as_ref()) else {
            return;
        };
        self.modified_reading_states.insert(fp);
        if let Some(info) = self.db.get_mut(&fp) {
            info.reader = Some(reader.clone());
        }
    }

    pub fn thumbnail_preview<P: AsRef<Path>>(&self, path: P) -> PathBuf {
        if path.as_ref().starts_with(THUMBNAIL_PREVIEWS_DIRNAME) {
            self.home.join(path.as_ref())
        } else {
            // No preview of a book that is gone: the path returned leads nowhere.
            self.known_fingerprint(path.as_ref())
                .map(|fp| self.thumbnail_preview_path(fp))
                .unwrap_or_default()
        }
    }

    pub fn set_status<P: AsRef<Path>>(&mut self, path: P, status: SimpleStatus) {
        let Some(fp) = self.known_fingerprint(path.as_ref()) else {
            return;
        };
        match status {
            SimpleStatus::New => {
                let kept = self.db.get_mut(&fp).is_some_and(|info| {
                    info.reader = info.reader.take().and_then(ReaderInfo::marked_new);
                    info.reader.is_some()
                });
                if kept {
                    self.modified_reading_states.insert(fp);
                    // The sync records the unread at once: an old state left on disk by a stop
                    // would pass for a new gesture.
                    self.flush_reading_states();
                } else {
                    self.erase_reading_state(fp).ok();
                    self.modified_reading_states.remove(&fp);
                }
            }
            SimpleStatus::Reading | SimpleStatus::Finished => {
                if let Some(info) = self.db.get_mut(&fp) {
                    let reader_info = info.reader.get_or_insert_with(ReaderInfo::default);
                    if reader_info.unread {
                        reader_info.unread = false;
                        reader_info.opened = Local::now().naive_local();
                    }
                    reader_info.finished = status == SimpleStatus::Finished;
                    self.modified_reading_states.insert(fp);
                    // At once as well: after a stop, the old status would go to the server as
                    // a new gesture.
                    self.flush_reading_states();
                }
            }
        }
    }

    /// What fails to be written stays pending, for the next call.
    pub fn flush(&mut self) {
        self.flush_reading_states();

        if self.has_db_changed {
            match save_json(&self.db, self.home.join(METADATA_FILENAME)) {
                Ok(()) => self.has_db_changed = false,
                Err(e) => eprintln!("Can't save database: {:#}.", e),
            }
        }
    }

    /// `flush` without the list of books, whose size grows with the library.
    pub fn flush_reading_states(&mut self) {
        let mut pending = std::mem::take(&mut self.modified_reading_states);
        pending.retain(|fp| {
            let Some(reader_info) = self.db.get(fp).and_then(|info| info.reader.as_ref()) else {
                return false;
            };
            let path = self.reading_state_path(*fp);
            if self.unread_states.contains(fp) {
                // The trial may roll back to a version that reads this file.
                if on_trial() {
                    return true;
                }
                // Written before the unread one moves: after a failed write or a power cut it is
                // still there, and the book does not look new.
                let new = path.with_extension("json.new");
                if let Err(e) = save_json(reader_info, &new) {
                    eprintln!("Can't save reading state: {:#}.", e);
                    return true;
                }
                if let Err(e) = set_aside(&path) {
                    if e.kind() != ErrorKind::NotFound {
                        eprintln!("Can't set aside the unread reading state {fp}: {e}.");
                        return true;
                    }
                }
                self.unread_states.remove(fp);
                return fs::rename(&new, &path)
                    .map_err(|e| eprintln!("Can't save reading state: {e}."))
                    .is_err();
            }
            save_json(reader_info, path)
                .map_err(|e| eprintln!("Can't save reading state: {:#}.", e))
                .is_err()
        });
        self.modified_reading_states = pending;
    }

    fn reading_state_path(&self, fp: Fp) -> PathBuf {
        self.home
            .join(READING_STATES_DIRNAME)
            .join(format!("{}.json", fp))
    }

    fn remove_layout_cache(&self, book_path: &Path) {
        if let Err(error) = remove_book_cache(&self.home, book_path) {
            eprintln!(
                "Can't remove layout cache for {}: {error}",
                book_path.display()
            );
        }
    }

    fn thumbnail_preview_path(&self, fp: Fp) -> PathBuf {
        self.home
            .join(THUMBNAIL_PREVIEWS_DIRNAME)
            .join(format!("{}.png", fp))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_hub::test_support::TempDir;

    fn library(tag: &str, names: &[&str]) -> (TempDir, Library) {
        let home = TempDir::new(&format!("lib-{tag}"));
        let mut lib = Library::new(&home).unwrap();
        for (i, name) in names.iter().enumerate() {
            let fp = Fp::from_str(&format!("{:016X}", i + 1)).unwrap();
            let mut info = Info::default();
            info.file.path = PathBuf::from(name);
            lib.paths.insert(info.file.path.clone(), fp);
            lib.db.insert(fp, info);
        }
        (home, lib)
    }

    fn vd(entries: &[(&str, &[&str])]) -> VirtualDirs {
        VirtualDirs {
            order: entries
                .iter()
                .map(|(n, ps)| (PathBuf::from(n), ps.iter().map(PathBuf::from).collect()))
                .collect(),
        }
    }

    fn names(files: &[Info]) -> Vec<String> {
        files
            .iter()
            .map(|i| i.file.path.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn virtual_dirs_list_libraries_as_directories() {
        let (_home, mut lib) = library(
            "virtual_dirs_list_libraries_as_directories",
            &["a", "b", "c"],
        );
        lib.set_virtual_dirs(Some(vd(&[("Readeck", &["a"]), ("Other", &["b"])])));
        let (_, dirs) = lib.list(&lib.home, None, true);
        let expected: BTreeSet<PathBuf> = ["Readeck", "Other"]
            .iter()
            .map(|n| lib.home.join(n))
            .collect();
        assert_eq!(dirs, expected);
    }

    #[test]
    fn a_directory_gone_or_empty_falls_back_to_its_group_then_home() {
        let (_tmp, mut lib) = library("fallback", &[]);
        let home = lib.home.clone();
        let fallback = |lib: &Library, dir: &str| lib.fallback_dir(&home.join(dir));
        lib.set_virtual_dirs(Some(vd(&[("G/A", &[]), ("G/B", &["b"]), ("C", &["c"])])));
        assert_eq!(fallback(&lib, "G/B"), home.join("G/B"));
        assert_eq!(fallback(&lib, "G/A"), home.join("G"));
        assert_eq!(fallback(&lib, "G/Gone"), home.join("G"));
        assert_eq!(fallback(&lib, "Gone/A"), home);
        lib.set_virtual_dirs(Some(vd(&[("G/A", &[]), ("C", &["c"])])));
        assert_eq!(fallback(&lib, "G/A"), home);
        // Nothing to show anywhere: no reason to leave a directory that is still there.
        lib.set_virtual_dirs(Some(vd(&[("G/A", &[])])));
        assert_eq!(fallback(&lib, "G/A"), home.join("G/A"));
        assert_eq!(fallback(&lib, "G/Gone"), home.join("G"));
    }

    #[test]
    fn a_remembered_directory_is_that_of_the_folders_still_there() {
        let (_tmp, lib) = library("remembered", &[]);
        let home = lib.home.clone();
        assert_eq!(lib.remembered_dir(), home);
        fs::create_dir_all(home.join("G/A")).unwrap();
        lib.remember_dir(&home.join("G/A"));
        assert_eq!(lib.remembered_dir(), home.join("G/A"));
        fs::remove_dir(home.join("G/A")).unwrap();
        assert_eq!(lib.remembered_dir(), home.join("G"));
        lib.remember_dir(&home);
        assert_eq!(lib.remembered_dir(), home);
    }

    #[test]
    fn dir_rank_is_first_appearance() {
        let (_home, mut lib) = library("dir_rank_is_first_appearance", &["a", "b", "c"]);
        lib.set_virtual_dirs(Some(vd(&[
            ("Zeta", &["a"]),
            ("Auteurs/B", &["b"]),
            ("Alpha", &["c"]),
            ("Auteurs/A", &["a"]),
        ])));
        let rank = |n: &str| lib.dir_rank(&lib.home.join(n));
        assert_eq!(rank("Zeta"), Some(0));
        assert_eq!(rank("Auteurs"), Some(1));
        assert_eq!(rank("Alpha"), Some(2));
        assert_eq!(rank("Auteurs/B"), Some(1));
        assert_eq!(rank("Auteurs/A"), Some(3));
        assert_eq!(rank("Nope"), None);
        assert_eq!(rank("AuteursX"), None);
        lib.set_virtual_dirs(None);
        assert_eq!(lib.dir_rank(&lib.home.join("Zeta")), None);
    }

    #[test]
    fn grouped_dirs_at_home_and_in_group() {
        let (_home, mut lib) = library("grouped_dirs_at_home_and_in_group", &["a", "b", "c", "d"]);
        lib.set_virtual_dirs(Some(vd(&[
            ("Readeck", &["d"]),
            ("Auteurs/A", &["c", "a"]),
            ("Auteurs/B", &["b", "a"]),
        ])));
        let set =
            |ns: &[&str]| -> BTreeSet<PathBuf> { ns.iter().map(|n| lib.home.join(n)).collect() };

        let (_, dirs) = lib.list(&lib.home, None, true);
        assert_eq!(dirs, set(&["Readeck", "Auteurs"]));

        let (files, dirs) = lib.list(lib.home.join("Auteurs"), None, false);
        assert_eq!(dirs, set(&["Auteurs/A", "Auteurs/B"]));
        assert_eq!(names(&files), ["c", "a", "b"]);

        let (files, dirs) = lib.list(lib.home.join("Auteurs/A"), None, false);
        assert!(dirs.is_empty());
        assert_eq!(names(&files), ["c", "a"]);
    }

    #[test]
    fn virtual_dir_lists_its_documents_in_rank_order() {
        let (_home, mut lib) = library(
            "virtual_dir_lists_its_documents_in_rank_order",
            &["a", "b", "c"],
        );
        lib.set_virtual_dirs(Some(vd(&[("Readeck", &["c", "a", "b"])])));
        let (files, dirs) = lib.list(lib.home.join("Readeck"), None, false);
        assert_eq!(names(&files), ["c", "a", "b"]);
        assert!(dirs.is_empty());
    }

    #[test]
    fn document_in_two_libraries_is_listed_once_at_home() {
        let (_home, mut lib) = library(
            "document_in_two_libraries_is_listed_once_at_home",
            &["a", "b", "c"],
        );
        lib.set_virtual_dirs(Some(vd(&[("X", &["b", "a"]), ("Y", &["c", "a"])])));
        let (files, _) = lib.list(&lib.home, None, false);
        assert_eq!(names(&files), ["b", "a", "c"]);
    }

    #[test]
    fn without_virtual_dirs_listing_is_unchanged() {
        let (_home, mut lib) = library(
            "without_virtual_dirs_listing_is_unchanged",
            &["a", "b", "c"],
        );
        lib.set_virtual_dirs(Some(vd(&[("X", &["a"])])));
        lib.set_virtual_dirs(None);
        let (files, dirs) = lib.list(&lib.home, None, false);
        assert_eq!(files.len(), 3);
        assert!(dirs.is_empty());
    }

    #[test]
    fn virtual_dir_honours_selected_sort() {
        let (_home, mut lib) = library("honours_sort", &["a", "b", "c"]);
        for (i, t) in ["Zeta", "Alpha", "Mid"].iter().enumerate() {
            lib.db.get_index_mut(i).unwrap().1.title = t.to_string();
        }
        lib.set_virtual_dirs(Some(vd(&[("R", &["a", "b", "c"])])));
        lib.sort(SortMethod::Title, false);
        let (files, _) = lib.list(lib.home.join("R"), None, false);
        assert_eq!(names(&files), ["b", "c", "a"]);
        lib.sort(SortMethod::Rank, false);
        let (files, _) = lib.list(lib.home.join("R"), None, false);
        assert_eq!(names(&files), ["a", "b", "c"]);
    }

    /// Two files of the same size, last modified in the same second.
    fn twins(home: &TempDir) -> SystemTime {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        for (name, content) in [("a.epub", "first"), ("b.epub", "other")] {
            write_at(home, name, content, time);
        }
        time
    }

    fn write_at(home: &TempDir, name: &str, content: &str, time: SystemTime) {
        let path = home.join(name);
        fs::write(&path, content).unwrap();
        File::open(&path).unwrap().set_modified(time).unwrap();
    }

    fn info(name: &str) -> Info {
        let mut info = Info {
            title: name.into(),
            ..Default::default()
        };
        info.file.path = name.into();
        info
    }

    fn title(lib: &Library, path: &str) -> Option<String> {
        lib.paths
            .get(Path::new(path))
            .and_then(|fp| lib.db.get(fp))
            .map(|i| i.title.clone())
    }

    fn sorted_names(lib: &Library) -> Vec<String> {
        let mut names = names(&lib.list(&lib.home, None, false).0);
        names.sort();
        names
    }

    #[test]
    fn only_epubs_are_imported_whatever_the_settings_list() {
        let (home, mut lib) = library("epub-only", &[]);
        let names = [
            "a.epub",
            "b.kepub.epub",
            "c.EPUB",
            "d.pdf",
            "e.cbz",
            "f.fb2",
            "g.mobi",
            "h.xps",
            "i.oxps",
            "j.txt",
            "k.kepub",
            "l.html",
            "m.htm",
        ];
        for (i, name) in names.iter().enumerate() {
            fs::write(home.join(name), "x".repeat(i + 1)).unwrap();
        }
        fs::write(home.join("pdf-without-extension"), "%PDF-1.7").unwrap();
        let settings: ImportSettings = toml::from_str(
            r#"allowed-kinds = ["epub", "pdf", "cbz", "fb2", "mobi", "xps", "oxps", "txt"]"#,
        )
        .unwrap();
        lib.import(&settings);
        assert_eq!(sorted_names(&lib), ["a.epub", "b.kepub.epub", "c.EPUB"]);
    }

    #[test]
    fn a_pdf_already_listed_keeps_its_file_and_state() {
        let (home, mut lib) = library("listed-pdf", &[]);
        fs::write(home.join("a.pdf"), "%PDF-1.7").unwrap();
        lib.add_document(info("a.pdf"));
        lib.sync_reader_info(
            "a.pdf",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        let state = lib.reading_state_path(lib.paths[Path::new("a.pdf")]);

        let mut lib = Library::new(&home).unwrap();
        lib.import(&ImportSettings::default());
        lib.flush();
        assert_eq!(sorted_names(&lib), ["a.pdf"]);
        assert!(home.join("a.pdf").exists() && state.exists());
    }

    #[test]
    fn same_size_and_second_are_added_apart() {
        let (home, mut lib) = library("twins-add", &[]);
        twins(&home);
        lib.add_document(info("a.epub"));
        lib.add_document(info("b.epub"));
        assert_eq!(title(&lib, "a.epub").as_deref(), Some("a.epub"));
        assert_eq!(title(&lib, "b.epub").as_deref(), Some("b.epub"));

        // Each keeps its own reading state, and an import finds nothing to change.
        lib.sync_reader_info(
            "a.epub",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        lib.import(&ImportSettings::default());
        assert!(!lib.has_db_changed);
        let lib = Library::new(&home).unwrap();
        let page = |path: &str| {
            lib.db[&lib.paths[Path::new(path)]]
                .reader
                .as_ref()
                .map(|r| r.current_page)
        };
        assert_eq!((page("a.epub"), page("b.epub")), (Some(7), None));
    }

    #[test]
    fn same_size_and_second_are_imported_apart() {
        let (home, mut lib) = library("twins-import", &[]);
        twins(&home);
        lib.import(&ImportSettings::default());
        assert_eq!(sorted_names(&lib), ["a.epub", "b.epub"]);
        lib.has_db_changed = false;
        lib.import(&ImportSettings::default());
        assert!(!lib.has_db_changed);
        assert_eq!(sorted_names(&lib), ["a.epub", "b.epub"]);
    }

    #[test]
    fn same_size_one_second_apart_are_imported_apart() {
        let (home, mut lib) = library("twins-drift", &[]);
        let time = twins(&home);
        write_at(&home, "b.epub", "other", time + Duration::from_secs(1));
        lib.import(&ImportSettings::default());
        assert_eq!(sorted_names(&lib), ["a.epub", "b.epub"]);
    }

    #[test]
    fn moved_file_keeps_its_entry() {
        let (home, mut lib) = library("moved", &[]);
        let time = twins(&home);
        fs::remove_file(home.join("b.epub")).unwrap();
        lib.add_document(info("a.epub"));
        fs::rename(home.join("a.epub"), home.join("c.epub")).unwrap();
        lib.import(&ImportSettings::default());
        assert_eq!(title(&lib, "c.epub").as_deref(), Some("a.epub"));

        // Moved within another operating system: its date drifts by one second.
        fs::remove_file(home.join("c.epub")).unwrap();
        write_at(&home, "d.epub", "first", time + Duration::from_secs(1));
        lib.import(&ImportSettings::default());
        assert_eq!(title(&lib, "d.epub").as_deref(), Some("a.epub"));
        assert_eq!(lib.db.len(), 1);
    }

    /// On FAT32, a file renamed from `a.epub` to `A.epub` is still found at `a.epub`. A hard link
    /// gives the same on any file system: two paths to one file.
    #[test]
    fn file_reached_by_two_paths_keeps_one_entry() {
        let (home, mut lib) = library("two-paths", &[]);
        twins(&home);
        fs::remove_file(home.join("b.epub")).unwrap();
        lib.add_document(info("a.epub"));
        lib.sync_reader_info(
            "a.epub",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        fs::hard_link(home.join("a.epub"), home.join("c.epub")).unwrap();
        lib.import(&ImportSettings::default());
        let pages: Vec<_> = lib
            .db
            .values()
            .map(|i| i.reader.as_ref().map(|r| r.current_page))
            .collect();
        assert_eq!(pages, [Some(7)]);
    }

    const FP: &str = "0000000000000001";

    fn state_file(home: &TempDir, suffix: &str) -> PathBuf {
        home.join(READING_STATES_DIRNAME)
            .join(format!("{FP}.json{suffix}"))
    }

    fn page_of(lib: &Library) -> Option<usize> {
        lib.db[&Fp::from_str(FP).unwrap()]
            .reader
            .as_ref()
            .map(|r| r.current_page)
    }

    #[test]
    fn a_reading_state_holding_css_tweaks_loses_nothing_else() {
        let (home, mut lib) = library("state-tweaks", &["a"]);
        lib.has_db_changed = true;
        lib.flush();
        // As saved by 2026.12.8 once a style was applied to a paragraph.
        fs::write(
            state_file(&home, ""),
            r#"{"opened":"2026-12-20 21:14:03","currentPage":4213,"pagesCount":98304,
"finished":false,"dithered":false,
"extraCss":"p.indent {margin:0; text-align:%textalign%;}\np.note {font-size:%fontsize%;}",
"pageNames":{"120":"1"},"bookmarks":[1200,4213],
"annotations":[{"note":"here","text":"some words","selection":[10,20],
"modified":"2026-12-20 21:10:00"}]}"#,
        )
        .unwrap();
        let mut lib = Library::new(&home).unwrap();
        let reader = lib.db[&Fp::from_str(FP).unwrap()].reader.clone().unwrap();
        lib.sync_reader_info("a", &reader);
        lib.flush();
        assert!(!state_file(&home, ".bad").exists());
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(state_file(&home, "")).unwrap()).unwrap();
        assert_eq!(saved["currentPage"], 4213);
        assert_eq!(saved["pageNames"]["120"], "1");
        assert_eq!(saved["bookmarks"], serde_json::json!([1200, 4213]));
        assert_eq!(saved["annotations"][0]["note"], "here");
        assert_eq!(saved["annotations"][0]["text"], "some words");
        assert_eq!(saved.get("extraCss"), None);
    }

    #[test]
    fn unreadable_reading_state_is_set_aside() {
        for content in ["", "{\"currentPage\": 1"] {
            let (home, mut lib) = library("state-bad", &["a"]);
            lib.has_db_changed = true;
            lib.flush();
            fs::write(state_file(&home, ""), content).unwrap();
            let mut lib = Library::new(&home).unwrap();
            lib.sync_reader_info(
                "a",
                &ReaderInfo {
                    current_page: 7,
                    ..Default::default()
                },
            );
            lib.flush();
            assert_eq!(
                fs::read_to_string(state_file(&home, ".bad")).unwrap(),
                content
            );
        }
    }

    /// A library with the book `a`, whose reading state holds "kept" and can't be read.
    fn denied_state(tag: &str) -> (TempDir, Library) {
        use std::os::unix::fs::PermissionsExt;
        let (home, mut lib) = library(tag, &["a"]);
        lib.has_db_changed = true;
        lib.flush();
        fs::write(state_file(&home, ""), "kept").unwrap();
        fs::set_permissions(state_file(&home, ""), fs::Permissions::from_mode(0o000)).unwrap();
        let lib = Library::new(&home).unwrap();
        (home, lib)
    }

    fn content(path: PathBuf) -> String {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::read_to_string(path).unwrap()
    }

    /// However often it is loaded, an unreadable state is set aside once, by the first save.
    #[test]
    fn unreadable_reading_state_is_kept_once_over_several_loads() {
        let (home, mut lib) = library("state-bad-loads", &["a"]);
        lib.has_db_changed = true;
        lib.flush();
        fs::write(state_file(&home, ""), "{").unwrap();
        let bad = || {
            fs::read_dir(home.join(READING_STATES_DIRNAME))
                .unwrap()
                .filter(|e| {
                    e.as_ref()
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .contains(".bad")
                })
                .count()
        };
        for _ in 0..3 {
            lib = Library::new(&home).unwrap();
            assert!(lib.state_lost("a"));
            lib.flush();
        }
        assert_eq!(
            (
                fs::read_to_string(state_file(&home, "")).unwrap().as_str(),
                bad()
            ),
            ("{", 0)
        );
        lib.sync_reader_info(
            "a",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        for _ in 0..2 {
            lib = Library::new(&home).unwrap();
        }
        assert!(!lib.state_lost("a"));
        assert_eq!(
            (
                fs::read_to_string(state_file(&home, ".bad"))
                    .unwrap()
                    .as_str(),
                bad()
            ),
            ("{", 1)
        );
    }

    /// The book it gives way to has a state of its own, read or not: neither is written over.
    #[test]
    fn an_unreadable_state_given_way_to_another_state_is_set_aside() {
        for theirs in ["{their", "read"] {
            let (home, mut lib) = library("state-handed", &["a", "b"]);
            lib.has_db_changed = true;
            lib.flush();
            let b = FP.replace('1', "2");
            let other = home.join(READING_STATES_DIRNAME).join(format!("{b}.json"));
            fs::write(state_file(&home, ""), "{mine").unwrap();
            if theirs == "read" {
                save_json(&ReaderInfo::default(), &other).unwrap();
            } else {
                fs::write(&other, theirs).unwrap();
            }
            let before = fs::read_to_string(&other).unwrap();
            let mut lib = Library::new(&home).unwrap();
            lib.hand_over_unread_state("a", "b");
            assert_eq!(
                fs::read_to_string(state_file(&home, ".bad")).unwrap(),
                "{mine",
                "{theirs}"
            );
            assert_eq!(fs::read_to_string(&other).unwrap(), before, "{theirs}");
        }
    }

    /// A new state that cannot be written leaves the unreadable one, and the book lost, not new.
    #[test]
    fn unreadable_state_stays_until_the_new_one_is_written() {
        let (home, mut lib) = library("state-unwritable", &["a"]);
        lib.has_db_changed = true;
        lib.flush();
        fs::write(state_file(&home, ""), "{").unwrap();
        // Directories in the way of the writes.
        for suffix in [".tmp", ".new"] {
            fs::create_dir(state_file(&home, suffix)).unwrap();
        }
        let mut lib = Library::new(&home).unwrap();
        lib.sync_reader_info(
            "a",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        assert!(Library::new(&home).unwrap().state_lost("a"));
        for suffix in [".tmp", ".new"] {
            fs::remove_dir(state_file(&home, suffix)).unwrap();
        }
        lib.flush();
        assert_eq!(fs::read_to_string(state_file(&home, ".bad")).unwrap(), "{");
        assert_eq!(page_of(&Library::new(&home).unwrap()), Some(7));
    }

    #[test]
    fn a_state_written_but_not_yet_renamed_is_taken_back_at_load() {
        let state = serde_json::to_string(&ReaderInfo {
            current_page: 7,
            ..Default::default()
        })
        .unwrap();
        let old = serde_json::to_string(&ReaderInfo {
            current_page: 3,
            ..Default::default()
        })
        .unwrap();
        // (`<fp>.json`, `<fp>.json.new`, the page loaded)
        for (current, new, page) in [
            (None, state.as_str(), Some(7)),
            (None, "{", None),
            (Some(old.as_str()), state.as_str(), Some(3)),
        ] {
            let (home, mut lib) = library("state-renaming", &["a"]);
            lib.has_db_changed = true;
            lib.flush();
            if let Some(current) = current {
                fs::write(state_file(&home, ""), current).unwrap();
            }
            fs::write(state_file(&home, ".new"), new).unwrap();
            let mut lib = Library::new(&home).unwrap();
            assert_eq!(page_of(&lib), page, "{current:?} {new}");
            // Nor does it come back once the book is marked new.
            lib.set_status("a", SimpleStatus::New);
            assert_eq!(
                page_of(&Library::new(&home).unwrap()),
                None,
                "{current:?} {new}"
            );
        }
    }

    #[test]
    fn a_book_marked_new_keeps_what_was_written_in_it() {
        let (home, mut lib) = library("unread-annotated", &["a"]);
        lib.sync_reader_info(
            "a",
            &ReaderInfo {
                current_page: 7,
                finished: true,
                annotations: vec![Default::default()],
                bookmarks: [3].into(),
                page_names: [(3, "iv".to_string())].into(),
                ..Default::default()
            },
        );
        lib.has_db_changed = true;
        lib.flush();
        lib.set_status("a", SimpleStatus::New);
        lib.flush();

        let mut lib = Library::new(&home).unwrap();
        let info = &lib.db[&Fp::from_str(FP).unwrap()];
        assert_eq!(info.simple_status(), SimpleStatus::New);
        let reader = info.reader.as_ref().expect("annotations kept");
        assert_eq!(reader.current_page, 0);
        assert!(!reader.finished);
        assert_eq!(reader.annotations.len(), 1);
        assert!(reader.bookmarks.contains(&3));
        assert!(reader.page_names.contains_key(&3));
        assert!(lib.resume_book(Path::new("a")).is_none());

        lib.set_status("a", SimpleStatus::Finished);
        lib.flush();
        let lib = Library::new(&home).unwrap();
        let info = &lib.db[&Fp::from_str(FP).unwrap()];
        assert_eq!(info.simple_status(), SimpleStatus::Finished);
        assert_eq!(info.reader.as_ref().unwrap().annotations.len(), 1);
    }

    #[test]
    fn a_status_is_on_disk_as_soon_as_set() {
        for status in [SimpleStatus::Reading, SimpleStatus::Finished] {
            let (home, mut lib) = library("state-status-written", &["a"]);
            lib.has_db_changed = true;
            lib.flush();

            lib.set_status("a", status);

            let lib = Library::new(&home).unwrap();
            let info = &lib.db[&Fp::from_str(FP).unwrap()];
            assert_eq!(info.simple_status(), status);
        }
    }

    #[test]
    fn an_erased_unreadable_state_is_kept_aside() {
        for remove in [false, true] {
            let (home, mut lib) = library("state-erased-kept", &["a"]);
            lib.has_db_changed = true;
            lib.flush();
            fs::write(state_file(&home, ""), "{").unwrap();
            let mut lib = Library::new(&home).unwrap();
            if remove {
                lib.remove("a").unwrap();
            } else {
                lib.set_status("a", SimpleStatus::New);
                assert!(!lib.state_lost("a"));
            }
            assert!(!state_file(&home, "").exists(), "removed: {remove}");
            let kept = fs::read_to_string(state_file(&home, ".bad")).ok();
            assert_eq!(kept.as_deref(), Some("{"), "removed: {remove}");
        }
    }

    /// The reading goes on being saved, the unread file kept aside.
    #[test]
    fn reading_state_that_cannot_be_read_is_set_aside_on_save() {
        let (home, mut lib) = denied_state("state-denied");
        lib.sync_reader_info(
            "a",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        assert_eq!(content(state_file(&home, ".bad")), "kept");
        assert_eq!(page_of(&Library::new(&home).unwrap()), Some(7));
    }

    #[test]
    fn an_erased_reading_state_is_no_longer_unread() {
        for remove in [false, true] {
            let (home, mut lib) = denied_state("state-erased");
            fs::write(home.join("a"), "book").unwrap();
            if remove {
                lib.remove("a").unwrap();
            } else {
                lib.set_status("a", SimpleStatus::New);
            }
            assert!(lib.unread_states.is_empty(), "removed: {remove}");
        }
    }

    /// An unread state keeps its protection when its book changes fingerprint.
    #[test]
    fn an_unread_reading_state_stays_protected_under_a_new_fingerprint() {
        let (home, mut lib) = denied_state("state-follows");
        fs::write(home.join("a"), "book").unwrap();
        lib.import(&ImportSettings::default());
        let fp = lib.paths[Path::new("a")];
        assert!(fp.to_string() != FP);
        lib.sync_reader_info(
            "a",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        let bad = home
            .join(READING_STATES_DIRNAME)
            .join(format!("{fp}.json.bad"));
        assert_eq!(content(bad), "kept");
    }

    #[test]
    fn failed_save_is_tried_again() {
        let (home, mut lib) = library("retry", &["a"]);
        // A directory in the way makes both writes fail.
        fs::create_dir(state_file(&home, "")).unwrap();
        fs::create_dir(home.join(METADATA_FILENAME)).unwrap();
        lib.has_db_changed = true;
        lib.sync_reader_info(
            "a",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        assert!(lib.has_db_changed, "the library believes itself saved");
        fs::remove_dir(state_file(&home, "")).unwrap();
        fs::remove_dir(home.join(METADATA_FILENAME)).unwrap();
        lib.flush();
        assert!(!lib.has_db_changed);
        assert_eq!(page_of(&Library::new(&home).unwrap()), Some(7));
    }

    #[test]
    fn leftover_temporary_files_are_ignored() {
        let (home, mut lib) = library("leftovers", &[]);
        fs::write(home.join("a.epub"), "book").unwrap();
        lib.import(&ImportSettings::default());
        lib.sync_reader_info(
            "a.epub",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        let fp = lib.paths[Path::new("a.epub")];
        let tmp = home
            .join(READING_STATES_DIRNAME)
            .join(format!("{fp}.json.tmp"));
        fs::write(&tmp, "{").unwrap();
        fs::write(home.join(format!("{METADATA_FILENAME}.tmp")), "{").unwrap();
        let mut lib = Library::new(&home).unwrap();
        lib.import(&ImportSettings::default());
        assert!(!lib.has_db_changed);
        assert_eq!(sorted_names(&lib), ["a.epub"]);
        assert_eq!(lib.db[&fp].reader.as_ref().map(|r| r.current_page), Some(7));
    }

    #[test]
    fn unreadable_list_is_set_aside() {
        for content in ["", "{\"0000"] {
            let (home, _) = library("list-bad", &[]);
            fs::write(home.join(METADATA_FILENAME), content).unwrap();
            let lib = Library::new(&home).unwrap();
            assert!(lib.db.is_empty());
            assert!(!home.join(METADATA_FILENAME).exists());
            assert_eq!(
                fs::read_to_string(home.join(".metadata.json.bad")).unwrap(),
                content
            );
        }
    }

    #[test]
    fn list_that_cannot_be_read_is_not_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let (home, _) = library("list-denied", &[]);
        let path = home.join(METADATA_FILENAME);
        fs::write(&path, "kept").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(Library::new(&home).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "kept");
        assert!(!home.join(".metadata.json.bad").exists());
    }

    #[test]
    fn a_book_gone_from_the_disk_is_left_alone() {
        let home = TempDir::new("lib-gone");
        let mut lib = Library::new(&home).unwrap();
        lib.add_document(info("gone.epub"));
        lib.sync_reader_info("gone.epub", &ReaderInfo::default());
        lib.set_status("gone.epub", SimpleStatus::Finished);
        assert!(!lib.thumbnail_preview("gone.epub").exists());
        assert!(lib.db.is_empty());
        assert!(lib.modified_reading_states.is_empty());
    }

    #[test]
    fn a_book_whose_folder_became_a_file_is_removed_with_its_state() {
        let home = TempDir::new("lib-replaced");
        fs::create_dir(home.join("sub")).unwrap();
        fs::write(home.join("sub/a.epub"), "book").unwrap();
        let mut lib = Library::new(&home).unwrap();
        lib.add_document(info("sub/a.epub"));
        lib.sync_reader_info("sub/a.epub", &ReaderInfo::default());
        lib.flush();

        fs::remove_dir_all(home.join("sub")).unwrap();
        fs::write(home.join("sub"), "not a folder").unwrap();
        lib.import(&ImportSettings::default());

        assert!(lib.db.is_empty());
        assert_eq!(
            fs::read_dir(home.join(READING_STATES_DIRNAME))
                .unwrap()
                .count(),
            0
        );
    }

    /// Entries that are listed but can't be examined, as a book removed in between.
    #[test]
    fn a_book_that_can_no_longer_be_examined_is_skipped_and_keeps_its_state() {
        use std::os::unix::fs::PermissionsExt;
        let home = TempDir::new("lib-unexaminable");
        fs::create_dir(home.join("sub")).unwrap();
        fs::write(home.join("sub/a.epub"), "book").unwrap();
        let mut lib = Library::new(&home).unwrap();
        lib.add_document(info("sub/a.epub"));
        lib.sync_reader_info("sub/a.epub", &ReaderInfo::default());
        lib.flush();
        let states = || {
            fs::read_dir(home.join(READING_STATES_DIRNAME))
                .unwrap()
                .count()
        };
        assert_eq!(states(), 1);

        // Listable but not examinable, then not even listable.
        for permissions in [0o400, 0o000] {
            fs::set_permissions(home.join("sub"), fs::Permissions::from_mode(permissions)).unwrap();
            assert!(lib.list(home.join("sub"), None, false).0.len() <= 1);
            lib.import(&ImportSettings::default());
            fs::set_permissions(home.join("sub"), fs::Permissions::from_mode(0o700)).unwrap();

            assert_eq!(states(), 1, "{permissions:o}");
            assert_eq!(lib.db.len(), 1);
        }
    }

    #[test]
    fn removed_book_added_back_is_new() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let (home, mut lib) = library("removed", &[]);
        let reading = || ReaderInfo {
            current_page: 7,
            ..Default::default()
        };
        // Removed from reader-kobo, then removed from the computer and found by an import.
        for by_hand in [false, true] {
            write_at(&home, "a.epub", "book", time);
            lib.add_document(info("a.epub"));
            lib.sync_reader_info("a.epub", &reading());
            lib.flush();
            if by_hand {
                fs::remove_file(home.join("a.epub")).unwrap();
                lib.import(&ImportSettings::default());
            } else {
                lib.remove("a.epub").unwrap();
            }
            write_at(&home, "a.epub", "book", time);
            lib.import(&ImportSettings::default());
            assert!(
                lib.db[&lib.paths[Path::new("a.epub")]].reader.is_none(),
                "by hand: {by_hand}"
            );
            lib.remove("a.epub").unwrap();
        }
    }

    /// What the removed "filesystem" mode left on disk: reading states, without a list.
    fn read_without_a_list(home: &TempDir, name: &str, page: usize) {
        let md = home.join(name).metadata().unwrap();
        let epoch = home.join(FAT32_EPOCH_FILENAME).metadata().unwrap();
        let fp = md.fingerprint(epoch.modified().unwrap()).unwrap();
        let reader = ReaderInfo {
            current_page: page,
            ..Default::default()
        };
        let path = home.join(READING_STATES_DIRNAME).join(format!("{fp}.json"));
        save_json(&reader, path).unwrap();
    }

    #[test]
    fn the_state_of_a_book_left_out_of_the_list_survives_a_removal() {
        let (home, _) = library("left-out", &[]);
        fs::write(home.join("kept.djvu"), "a kind no longer imported").unwrap();
        read_without_a_list(&home, "kept.djvu", 7);
        let states = || {
            fs::read_dir(home.join(READING_STATES_DIRNAME))
                .unwrap()
                .count()
        };
        fs::write(home.join("gone.epub"), "gone soon").unwrap();
        let mut lib = Library::new(&home).unwrap();
        lib.import(&ImportSettings::default());
        lib.sync_reader_info("gone.epub", &ReaderInfo::default());
        lib.flush();
        assert_eq!(states(), 2);

        fs::remove_file(home.join("gone.epub")).unwrap();
        lib.import(&ImportSettings::default());
        assert_eq!(states(), 1);
    }

    /// The list is one from before the library stopped using it: the book was replaced since.
    #[test]
    fn a_stale_list_does_not_bring_back_an_older_state() {
        let (home, mut lib) = library("stale-list", &[]);
        fs::write(home.join("a.epub"), "book").unwrap();
        lib.import(&ImportSettings::default());
        lib.sync_reader_info(
            "a.epub",
            &ReaderInfo {
                current_page: 3,
                ..Default::default()
            },
        );
        lib.flush();
        fs::write(home.join("a.epub"), "another edition").unwrap();
        read_without_a_list(&home, "a.epub", 7);

        let mut lib = Library::new(&home).unwrap();
        lib.import(&ImportSettings::default());
        lib.flush();
        let lib = Library::new(&home).unwrap();
        assert_eq!(
            lib.db[&lib.paths[Path::new("a.epub")]]
                .reader
                .as_ref()
                .map(|r| r.current_page),
            Some(7)
        );
    }

    #[test]
    fn the_leftover_write_of_a_removed_book_does_not_come_back() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let (home, mut lib) = library("removed-leftover", &[]);
        write_at(&home, "a.epub", "book", time);
        lib.import(&ImportSettings::default());
        let page = |current_page| ReaderInfo {
            current_page,
            ..Default::default()
        };
        lib.sync_reader_info("a.epub", &page(3));
        lib.flush();
        let new = lib
            .reading_state_path(lib.paths[Path::new("a.epub")])
            .with_extension("json.new");
        save_json(&page(9), new).unwrap();
        fs::remove_file(home.join("a.epub")).unwrap();
        lib.import(&ImportSettings::default());
        lib.flush();

        let mut lib = Library::new(&home).unwrap();
        write_at(&home, "a.epub", "book", time);
        lib.import(&ImportSettings::default());
        let reader = &lib.db[&lib.paths[Path::new("a.epub")]].reader;
        assert_eq!(reader.as_ref().map(|r| r.current_page), None);
    }

    #[test]
    fn rebuilding_keeps_the_states_left() {
        let (home, mut lib) = library("rebuild", &[]);
        twins(&home);
        fs::write(home.join("gone.epub"), "gone soon").unwrap();
        lib.import(&ImportSettings::default());
        lib.sync_reader_info(
            "b.epub",
            &ReaderInfo {
                current_page: 7,
                ..Default::default()
            },
        );
        lib.flush();
        fs::write(home.join(METADATA_FILENAME), "{").unwrap();
        let mut lib = Library::new(&home).unwrap();
        // Only some books are back when an import removes one: the states of the others stay.
        lib.add_document(info("a.epub"));
        lib.add_document(info("gone.epub"));
        fs::remove_file(home.join("gone.epub")).unwrap();
        lib.import(&ImportSettings::default());
        assert_eq!(
            lib.db[&lib.paths[Path::new("b.epub")]]
                .reader
                .as_ref()
                .map(|r| r.current_page),
            Some(7)
        );
        lib.flush();
        let lib = Library::new(&home).unwrap();
        assert_eq!(
            lib.db[&lib.paths[Path::new("b.epub")]]
                .reader
                .as_ref()
                .map(|r| r.current_page),
            Some(7)
        );
    }

    #[test]
    fn a_reading_state_with_the_settings_of_fixed_pages_keeps_everything_else() {
        let margin = r#"{"top":0.1,"right":0.0,"bottom":0.0,"left":0.2}"#;
        for old in [
            format!(r#""croppingMargins":{margin}"#),
            format!(r#""croppingMargins":[{margin},{margin}]"#),
            r#""zoomMode":"FitToPage""#.to_string(),
            r#""zoomMode":"FitToWidth""#.to_string(),
            r#""zoomMode":{"Custom":2.5}"#.to_string(),
            r#""scrollMode":"Screen""#.to_string(),
            r#""scrollMode":"Page""#.to_string(),
            r#""pageOffset":{"x":12,"y":340}"#.to_string(),
            r#""screenMarginWidth":5"#.to_string(),
        ] {
            let dir = TempDir::new("fixed-page-state");
            let path = dir.join("state.json");
            let state = format!(
                r#"{{"opened":"2024-05-01 10:00:00","currentPage":42,"pagesCount":100,"rotation":1,
                "marginWidth":6,"fontSize":13.0,"contrastExponent":2.0,"bookmarks":[7],{old}}}"#
            );
            fs::write(&path, state).unwrap();

            let state = load_reading_state(&path).unwrap_or_else(|e| panic!("{old}: {e}"));

            assert_eq!((state.current_page, state.pages_count), (42, 100), "{old}");
            assert_eq!(state.rotation, Some(1), "{old}");
            assert_eq!(state.margin_width, Some(6), "{old}");
            assert_eq!(state.font_size, Some(13.0), "{old}");
            assert_eq!(state.contrast_exponent, Some(2.0), "{old}");
            assert!(state.bookmarks.contains(&7), "{old}");
        }
    }
}
