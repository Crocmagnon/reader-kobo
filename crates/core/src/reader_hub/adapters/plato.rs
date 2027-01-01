//! Plato's library seen by the sync: its `Info` built from the manifest, its reading states
//! read back as `NativeDoc`s, a `NativePlan` applied to it.

use crate::clock;
use crate::library::{Library, VirtualDirs};
use crate::metadata::{Info, ReaderInfo, SimpleStatus};
use crate::reader_hub::domain::file_name;
use crate::reader_hub::domain::types::{LocalStatus, NativeDoc, NativePlan, Reply, ServerDoc};
use jiff::Timestamp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

pub fn info_from_manifest_document(doc: &ServerDoc) -> Info {
    let mut info = Info {
        title: doc.title.clone(),
        author: doc.authors.join(", "),
        site: doc.site.clone(),
        language: doc.lang.clone(),
        identifier: doc.id.clone(),
        series: doc.series.clone(),
        number: if doc.series_index == 0.0 {
            String::new()
        } else {
            format!("{}", doc.series_index)
        },
        ..Info::default()
    };
    if let Ok(added) = doc.added_at.parse::<Timestamp>() {
        info.added = added.to_zoned_datetime(clock::time_zone()).datetime();
    }
    info.file.path = PathBuf::from(file_name(&doc.id, &doc.file));
    info.file.kind = "epub".to_string();
    info.file.size = doc.file_size;
    info
}

/// Plato's reading state of a document, as the sync reads it.
pub fn native_doc(doc: &ServerDoc, reader: Option<&ReaderInfo>) -> NativeDoc {
    let (status, offset) = match reader.filter(|r| !r.unread && !r.at_start) {
        None => (LocalStatus::New, None),
        Some(r) if r.finished => (LocalStatus::Finished, Some(r.current_page)),
        Some(r) => (LocalStatus::Reading, Some(r.current_page)),
    };
    NativeDoc {
        id: doc.id.clone(),
        version: doc.file.clone(),
        status,
        offset,
        lost: false,
    }
}

/// The library's entries for the manifest's documents. A new version is not in while the old
/// one is open or until it is downloaded: the old one is then what is read, and its `version`
/// is what its file name holds of it.
pub fn local_docs(lib: &Library, manifest: &Reply) -> Vec<NativeDoc> {
    // Gathered once: a scan of the list per document holds the interface up on a large one.
    let mut listed: BTreeMap<&str, Vec<&Info>> = BTreeMap::new();
    for info in lib.db.values() {
        if let Some(id) = hub_id(info) {
            listed.entry(id).or_default().push(info);
        }
    }
    manifest
        .documents
        .iter()
        .filter_map(|d| {
            let path = file_name(&d.id, &d.file);
            let is_current = |info: &Info| info.file.path == Path::new(&path);
            let info = listed
                .get(d.id.as_str())
                .into_iter()
                .flatten()
                .copied()
                .chain(entry(lib, &path))
                .max_by_key(|info| {
                    let lost = lib.state_lost(&info.file.path);
                    let opened = info.reader.as_ref().map(|r| r.opened);
                    // The current version's own lost state is newer than what an old one holds.
                    // Then a state, read or lost, over none: a version listed without one has
                    // not taken over the old one's yet.
                    (
                        lost && is_current(info),
                        opened.is_some(),
                        lost,
                        is_current(info),
                        opened,
                    )
                })?;
            let lost = lib.state_lost(&info.file.path);
            let mut doc = NativeDoc {
                lost,
                ..native_doc(d, info.reader.as_ref())
            };
            if !is_current(info) {
                let name = info.file.path.to_str()?;
                doc.version = name
                    .strip_prefix(&format!("{}-", d.id))?
                    .strip_suffix(".epub")?
                    .to_string();
            }
            Some(doc)
        })
        .collect()
}

/// The reader-hub document stored at `path`, if it is one.
pub fn document_id(lib: &Library, path: &Path) -> Option<String> {
    lib.paths
        .get(path)
        .and_then(|fp| lib.db.get(fp))
        .and_then(hub_id)
        .map(str::to_string)
}

/// Brings the library in line with the manifest: adds (or updates) the documents whose file is on disk,
/// removes unlisted documents and superseded versions, applies the plan's statuses and
/// positions, shows the manifest's libraries. `open` is left as it is: the reader would
/// overwrite its state on close, and the sync on close brings it in line.
/// Returns the documents whose part of the plan was left out for being `open`: they opened
/// after the worker's last read of it, just before adopting.
pub fn apply(
    lib: &mut Library,
    plan: &NativePlan,
    manifest: &Reply,
    open: Option<&str>,
) -> Vec<String> {
    claim_old_versions(lib, manifest);
    let ours: Vec<(String, PathBuf, Option<ReaderInfo>)> = lib
        .db
        .values()
        .filter_map(|info| {
            Some((
                hub_id(info)?.to_string(),
                info.file.path.clone(),
                info.reader.clone(),
            ))
        })
        .collect();
    let current: BTreeMap<&str, String> = manifest
        .documents
        .iter()
        .map(|d| (d.id.as_str(), file_name(&d.id, &d.file)))
        .collect();

    for d in &manifest.documents {
        let path = &current[d.id.as_str()];
        let mut info = info_from_manifest_document(d);
        // Already listed, or imported by Plato from the EPUB: the manifest's metadata wins.
        let fp = lib.paths.get(Path::new(path)).copied();
        let states = ours
            .iter()
            .filter(|(id, ..)| id == &d.id)
            .filter_map(|(_, p, r)| Some((p, r.as_ref()?)));
        let inherited = states
            .clone()
            .map(|(_, r)| r)
            .max_by_key(|r| r.opened)
            .cloned();
        // The versions about to go: what was written in them stays.
        let add_writings = |reader: &mut ReaderInfo| {
            states
                .clone()
                .filter(|(p, _)| p.as_path() != Path::new(path))
                .fold(false, |added, (_, r)| reader.add_writings(r) | added)
        };
        if let Some(old) = fp.and_then(|fp| lib.db.get_mut(&fp)) {
            let own = old.reader.clone();
            if (
                &old.title,
                &old.author,
                &old.site,
                &old.language,
                &old.identifier,
                &old.series,
                &old.number,
            ) != (
                &info.title,
                &info.author,
                &info.site,
                &info.language,
                &info.identifier,
                &info.series,
                &info.number,
            ) {
                (
                    old.title,
                    old.author,
                    old.site,
                    old.language,
                    old.identifier,
                    old.series,
                    old.number,
                ) = (
                    info.title,
                    info.author,
                    info.site,
                    info.language,
                    info.identifier,
                    info.series,
                    info.number,
                );
                lib.has_db_changed = true;
            }
            // Imported before this ran: the old version, about to go, hands its state over, or
            // only its writings if this one has been read since.
            let unread = own.is_none();
            if let Some(mut reader) = own.or(inherited).filter(|_| open != Some(d.id.as_str())) {
                if add_writings(&mut reader) || unread {
                    lib.sync_reader_info(path, &reader);
                }
            }
            continue;
        }
        if open == Some(d.id.as_str()) || !lib.home.join(path).exists() {
            continue;
        }
        // The old file's offset, until the plan brings the position converted into this one.
        info.reader = inherited.map(|mut reader| {
            add_writings(&mut reader);
            reader
        });
        lib.add_document(info);
    }

    // What a new version took over is written before the old one goes: a power cut loses neither.
    lib.flush();
    for (id, path, _) in &ours {
        let keep = match current.get(id.as_str()) {
            None => false,
            // An old version goes once the current one is in, its state written (a full disk or
            // an update on trial may hold it back).
            Some(now) => now == path || entry(lib, now).is_none() || lib.has_unsaved_state(now),
        };
        if !keep && open != Some(id.as_str()) {
            if let Some(now) = current.get(id.as_str()) {
                lib.hand_over_unread_state(path.as_path(), Path::new(now));
            }
            if let Err(e) = lib.remove(path) {
                eprintln!("reader-hub: can't remove {}: {:#}", path.display(), e);
            }
        }
    }

    // The reader would overwrite it on close; the worker plans it again then.
    let skipped: BTreeSet<&String> = plan
        .documents()
        .filter(|id| open == Some(id.as_str()))
        .collect();
    for id in &skipped {
        eprintln!("reader-hub: {id}: opened while its reply was on the way, not applied");
    }

    for (id, status) in &plan.apply_status {
        if !skipped.contains(id) {
            set_status(lib, manifest, id, *status);
        }
    }

    for (id, offset, pages_count) in &plan.apply_position {
        if skipped.contains(id) {
            continue;
        }
        let Some(path) = current.get(id.as_str()) else {
            continue;
        };
        // A new document has no reading state to hold a position.
        let Some(mut reader) = entry(lib, path).and_then(|info| info.reading().cloned()) else {
            continue;
        };
        reader.current_page = *offset;
        reader.pages_count = *pages_count;
        lib.sync_reader_info(path, &reader);
    }

    lib.set_virtual_dirs(Some(virtual_dirs(manifest)));
    skipped.into_iter().cloned().collect()
}

/// Makes ours the files of older versions that a rebuilt list lost, or holds under the EPUB's
/// own identifier: the new version takes over their reading state, and they are removed.
fn claim_old_versions(lib: &mut Library, manifest: &Reply) {
    let Ok(entries) = fs::read_dir(&lib.home) else {
        return;
    };
    let names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    for d in &manifest.documents {
        let current = file_name(&d.id, &d.file);
        for name in names
            .iter()
            .filter(|n| **n != current && is_version_of(n, &d.id))
        {
            match lib
                .paths
                .get(Path::new(name))
                .and_then(|fp| lib.db.get_mut(fp))
            {
                Some(info) if info.identifier != d.id => {
                    info.identifier = d.id.clone();
                    lib.has_db_changed = true;
                }
                Some(_) => {}
                None => {
                    let mut info = info_from_manifest_document(d);
                    info.file.path = PathBuf::from(name);
                    lib.add_document(info);
                }
            }
        }
    }
}

/// Whether `name` is what `file_name` gives a version of the document `id`: versions are
/// SHA-256 digests, of which it keeps 12 digits. Strict, as such a file gets removed.
fn is_version_of(name: &str, id: &str) -> bool {
    name.strip_prefix(id)
        .and_then(|rest| rest.strip_prefix('-')?.strip_suffix(".epub"))
        .is_some_and(|v| is_hex(v, 12))
}

/// Sets the status of the manifest's document `id`, if the library holds it.
pub fn set_status(lib: &mut Library, manifest: &Reply, id: &str, status: LocalStatus) {
    let Some(d) = manifest.documents.iter().find(|d| d.id == id) else {
        return;
    };
    let path = file_name(&d.id, &d.file);
    if entry(lib, &path).is_none() {
        return;
    }
    let status = match status {
        LocalStatus::New => SimpleStatus::New,
        LocalStatus::Reading => SimpleStatus::Reading,
        LocalStatus::Finished => SimpleStatus::Finished,
    };
    lib.set_status(&path, status);
}

/// The manifest's libraries, each listing its documents in rank order. A library in a known
/// group is `<group>/<library>`, any other `<library>`. Names are made safe for a path, and
/// unique among lone libraries and groups at the top, and among a group's libraries inside it.
pub fn virtual_dirs(manifest: &Reply) -> VirtualDirs {
    // A lone collection keeps its name whatever the order: reserve them before the groups'.
    let mut top = HashSet::new();
    let mut lone = VecDeque::new();
    for l in manifest
        .libraries
        .iter()
        .filter(|l| !manifest.groups.iter().any(|g| g.id == l.group))
    {
        lone.push_back(unique(safe(&l.name), &mut top));
    }
    // Group ID → (its directory, the names taken in it), from its first library on.
    let mut groups: HashMap<&str, (String, HashSet<String>)> = HashMap::new();
    let order = manifest
        .libraries
        .iter()
        .map(|l| {
            let dir = match manifest.groups.iter().find(|g| g.id == l.group) {
                None => PathBuf::from(
                    lone.pop_front()
                        .expect("one name was reserved per lone library"),
                ),
                Some(g) => {
                    let (name, taken) = groups
                        .entry(&g.id)
                        .or_insert_with(|| (unique(safe(&g.name), &mut top), HashSet::new()));
                    Path::new(name).join(unique(safe(&l.name), taken))
                }
            };
            let mut docs: Vec<_> = manifest
                .documents
                .iter()
                .filter_map(|d| {
                    d.ranks
                        .get(&l.id)
                        .map(|&rank| (rank, file_name(&d.id, &d.file)))
                })
                .collect();
            docs.sort();
            (
                dir,
                docs.into_iter().map(|(_, p)| PathBuf::from(p)).collect(),
            )
        })
        .collect();
    VirtualDirs { order }
}

/// One path component, never a parent, a current directory or a separator: virtual paths never
/// touch the disk, but `Path` would fold `Group/.` and climb out of `Group/..`.
fn safe(name: &str) -> String {
    match name {
        "." => "\u{2024}".to_string(),
        ".." => "\u{2025}".to_string(),
        _ => name.replace('/', "\u{2215}"),
    }
}

/// `name`, or `name (2)`, `name (3)`… the first not yet in `taken`, which it is added to.
fn unique(name: String, taken: &mut HashSet<String>) -> String {
    if taken.insert(name.clone()) {
        return name;
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|c| taken.insert(c.clone()))
        .expect("an endless range of names has a free one")
}

fn entry<'a>(lib: &'a Library, path: &str) -> Option<&'a Info> {
    lib.paths.get(Path::new(path)).and_then(|fp| lib.db.get(fp))
}

/// The reader-hub document `info` is a file of, going by its name, `<id>-<version prefix>.epub`
/// as the worker stores its downloads. A book an import listed again after its list was lost
/// has no identifier of ours: its name alone then tells, held to reader-hub's 32-digit ids, as
/// what this takes for ours may get removed.
fn hub_id(info: &Info) -> Option<&str> {
    if info.file.path.parent() != Some(Path::new("")) {
        return None;
    }
    let name = info.file.path.to_str()?.strip_suffix(".epub")?;
    let listed = name
        .strip_prefix(info.identifier.as_str())
        .is_some_and(|rest| rest.starts_with('-'));
    if listed && !info.identifier.is_empty() {
        return Some(&info.identifier);
    }
    let (id, version) = name.rsplit_once('-')?;
    (is_hex(id, 32) && is_hex(version, 12)).then_some(id)
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn is_ours(info: &Info) -> bool {
    hub_id(info).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::TextLocation;
    use crate::library::{METADATA_FILENAME, READING_STATES_DIRNAME};
    use crate::metadata::Annotation;
    use crate::metadata::BookQuery;
    use crate::reader_hub::domain::adopt::adopt;
    use crate::reader_hub::domain::queue::record_local;
    use crate::reader_hub::domain::types::{ClientState, GroupDef, Kind, LibraryDef, LocalDoc};
    use crate::reader_hub::test_support::{manifest, TempDir, ARTICLE};
    use crate::settings::ImportSettings;
    use std::fs;

    #[test]
    fn info_from_manifest_document() {
        let m = manifest();
        let info = super::info_from_manifest_document(&m.documents[0]);
        assert_eq!(info.title, "First");
        assert_eq!(info.author, "A");
        assert_eq!(info.identifier, "d1");
        assert_eq!(info.language, "en");
        assert_eq!(info.file.path, PathBuf::from("d1-v1.epub"));
        assert_eq!(info.file.kind, "epub");
        assert_eq!(info.file.size, 1234);
        let added: Timestamp = "2026-11-01T10:00:00Z".parse().unwrap();
        let added = added.to_zoned_datetime(clock::time_zone());
        assert_eq!(info.added, added.datetime());
        assert!(info.reader.is_none());

        assert_eq!((&*info.series, &*info.number), ("Arsène Lupin", "2.5"));

        // No author: the article is listed under its site.
        let info = super::info_from_manifest_document(&m.documents[1]);
        assert_eq!((&*info.author, info.byline()), ("", "example.org"));
        assert_eq!((&*info.series, &*info.number), ("", ""));
    }

    // The same cases as the X4 Pro's library search: site, author, series with its number.
    #[test]
    fn a_synced_document_is_found_by_its_site_its_author_and_its_volume() {
        let mut doc = manifest().documents[0].clone();
        doc.title = "Le Phare".to_string();
        doc.site = "Le Monde".to_string();
        doc.authors = vec!["Ann Martin".to_string()];
        (doc.series, doc.series_index) = ("Saga".to_string(), 2.0);
        let info = super::info_from_manifest_document(&doc);
        let finds = |query: &str| BookQuery::new(query).unwrap().is_match(&info);
        assert_eq!(info.byline(), "Le Monde");
        for query in ["le monde", "martin", "saga 2", "Saga #2"] {
            assert!(finds(query), "{query}");
        }
        assert!(!finds("saga 3"));
        // "Rechercher l'auteur" looks for the author only.
        assert!(finds("'a Ann Martin"));
        assert!(!finds("'a Le Monde"));
    }

    /// The fixture's manifest with these groups (id, name) and libraries (id, name, group).
    fn with_libraries(groups: &[(&str, &str)], libraries: &[(&str, &str, &str)]) -> Reply {
        let mut m = manifest();
        m.groups = groups
            .iter()
            .map(|(id, name)| GroupDef {
                id: id.to_string(),
                name: name.to_string(),
            })
            .collect();
        m.libraries = libraries
            .iter()
            .map(|(id, name, group)| LibraryDef {
                id: id.to_string(),
                name: name.to_string(),
                sources: vec![],
                labels: vec![],
                status: String::new(),
                sort: vec![],
                group: group.to_string(),
            })
            .collect();
        m
    }

    fn dir_paths(m: &Reply) -> Vec<PathBuf> {
        virtual_dirs(m).order.into_iter().map(|(p, _)| p).collect()
    }

    fn paths(ps: &[&str]) -> Vec<PathBuf> {
        ps.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn virtual_dirs_nest_grouped_collections() {
        let m = with_libraries(
            &[("g", "Auteurs")],
            &[
                ("readeck", "Readeck", ""),
                ("g:A", "A", "g"),
                ("g:B", "B", "g"),
            ],
        );
        assert_eq!(dir_paths(&m), paths(&["Readeck", "Auteurs/A", "Auteurs/B"]));
        assert_eq!(virtual_dirs(&m).order[1].1, paths(&["d1-v1.epub"]));
    }

    #[test]
    fn virtual_dirs_keep_manifest_order() {
        let m = with_libraries(
            &[("g", "Auteurs")],
            &[
                ("z", "Zeta", ""),
                ("g:B", "B", "g"),
                ("a", "Alpha", ""),
                ("g:A", "A", "g"),
            ],
        );
        assert_eq!(
            dir_paths(&m),
            paths(&["Zeta", "Auteurs/B", "Alpha", "Auteurs/A"])
        );
    }

    #[test]
    fn virtual_dirs_lone_collection_keeps_its_name() {
        let m = with_libraries(
            &[("v", "Veille")],
            &[("v:go", "go", "v"), ("veille", "Veille", "")],
        );
        assert_eq!(dir_paths(&m), paths(&["Veille (2)/go", "Veille"]));
    }

    #[test]
    fn virtual_dirs_names_are_safe_and_unique() {
        let m = with_libraries(
            &[("v", "Veille")],
            &[
                ("veille", "Veille", ""),
                ("v:ci/cd", "ci/cd", "v"),
                ("v:ci/cd2", "ci/cd", "v"),
                ("v:.", ".", "v"),
                ("v:..", "..", "v"),
            ],
        );
        assert_eq!(
            dir_paths(&m),
            paths(&[
                "Veille",
                "Veille (2)/ci∕cd",
                "Veille (2)/ci∕cd (2)",
                "Veille (2)/․",
                "Veille (2)/‥"
            ])
        );
    }

    #[test]
    fn virtual_dirs_drop_group_without_collections() {
        // An empty group takes no directory nor name; an unknown group leaves its collection lone.
        let m = with_libraries(&[("e", "Vide")], &[("vide", "Vide", ""), ("x:A", "A", "x")]);
        assert_eq!(dir_paths(&m), paths(&["Vide", "A"]));
    }

    #[test]
    fn apply_updates_series_of_existing_entry() {
        let (_home, mut lib) = library("series");
        let m = manifest();
        copy(&lib, "d1-v1.epub", 0);
        let mut info = super::info_from_manifest_document(&m.documents[0]);
        (info.series, info.number) = (String::new(), String::new());
        lib.add_document(info);
        apply(&mut lib, &NativePlan::default(), &m, None);
        let d1 = entry(&lib, "d1-v1.epub").unwrap();
        assert_eq!((&*d1.series, &*d1.number), ("Arsène Lupin", "2.5"));
    }

    #[test]
    fn native_doc() {
        let d1 = &manifest().documents[0];
        let new = super::native_doc(d1, None);
        assert_eq!((new.status, new.offset), (LocalStatus::New, None));
        let mut r = ReaderInfo::default();
        r.current_page = 900;
        r.finished = true;
        let done = super::native_doc(d1, Some(&r));
        assert_eq!(
            (done.status, done.offset),
            (LocalStatus::Finished, Some(900))
        );
        r.finished = false;
        let reading = super::native_doc(d1, Some(&r));
        assert_eq!(
            reading,
            NativeDoc {
                id: "d1".into(),
                version: "v1".into(),
                status: LocalStatus::Reading,
                offset: Some(900),
                lost: false
            }
        );
    }

    #[test]
    fn open_document_is_left_as_is() {
        let (_home, mut lib) = library("open");
        let m = manifest();
        for (n, name) in ["d1-v1.epub", "d2-old.epub", "d2-v2.epub"]
            .iter()
            .enumerate()
        {
            copy(&lib, name, n as u64);
        }
        for (id, name) in [("d1", "d1-v1.epub"), ("d2", "d2-old.epub")] {
            let mut info = super::info_from_manifest_document(&m.documents[0]);
            (info.identifier, info.file.path) = (id.into(), name.into());
            info.reader = Some(ReaderInfo::default());
            lib.add_document(info);
        }
        let plan = NativePlan {
            apply_status: vec![("d1".into(), LocalStatus::Finished)],
            apply_position: vec![("d1".into(), 500, 1000)],
            ..NativePlan::default()
        };
        // The new version comes in once the old one is closed.
        apply(&mut lib, &NativePlan::default(), &m, Some("d2"));
        assert!(entry(&lib, "d2-v2.epub").is_none());
        assert!(entry(&lib, "d2-old.epub").is_some());
        // "d1" is in the plan twice over, and reported once.
        assert_eq!(apply(&mut lib, &plan, &m, Some("d1")), ["d1"]);
        let d1 = entry(&lib, "d1-v1.epub").unwrap().reader.clone().unwrap();
        assert_eq!((d1.finished, d1.current_page), (false, 0));
        assert!(entry(&lib, "d2-v2.epub").is_some());
        assert!(entry(&lib, "d2-old.epub").is_none());
    }

    /// Plato fingerprints a file by its size and mtime: makes each copy distinct.
    fn copy(lib: &Library, name: &str, n: u64) {
        fs::copy(ARTICLE, lib.home.join(name)).unwrap();
        let f = fs::File::options()
            .write(true)
            .open(lib.home.join(name))
            .unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(400_000_000 + n))
            .unwrap();
    }

    fn library(name: &str) -> (TempDir, Library) {
        let home = TempDir::new(&format!("plato-{name}"));
        let lib = Library::new(&home).unwrap();
        (home, lib)
    }

    /// A stop must not leave a received status without its position: the old page would go to
    /// the server as a new reading.
    #[test]
    fn a_status_received_is_not_on_disk_before_its_position() {
        let (home, mut lib) = library("status-with-position");
        let m = manifest();
        for (n, d) in m.documents.iter().enumerate() {
            let mut info = super::info_from_manifest_document(d);
            copy(&lib, info.file.path.to_str().unwrap(), n as u64);
            info.reader = Some(ReaderInfo {
                current_page: 900,
                finished: true,
                annotations: vec![Annotation::default()],
                ..ReaderInfo::default()
            });
            lib.add_document(info);
        }
        lib.flush();
        let ids: Vec<String> = m.documents.iter().map(|d| d.id.clone()).collect();
        let plan = NativePlan {
            apply_status: vec![
                (ids[0].clone(), LocalStatus::Reading),
                // Marked unread with annotations to keep: its state is written, not erased.
                (ids[1].clone(), LocalStatus::New),
            ],
            apply_position: vec![(ids[0].clone(), 100, 1000)],
            ..NativePlan::default()
        };

        apply(&mut lib, &plan, &m, None);

        let on_disk = Library::new(&home).unwrap();
        let first = super::info_from_manifest_document(&m.documents[0])
            .file
            .path;
        let r = entry(&on_disk, first.to_str().unwrap())
            .and_then(|i| i.reader.clone())
            .unwrap();
        assert_eq!((r.finished, r.current_page), (true, 900));
    }

    #[test]
    fn plan_is_applied_to_the_library() {
        let (_home, mut lib) = library("apply");
        let mut m = manifest();
        m.documents[1].ranks.insert("readeck-unread".into(), 0);
        m.documents[0].ranks.insert("readeck-unread".into(), 1);
        for (n, name) in [
            "d1-v1.epub",
            "d2-v2.epub",
            "gone-v0.epub",
            "open-v0.epub",
            "d2-old.epub",
            "book.epub",
        ]
        .iter()
        .enumerate()
        {
            copy(&lib, name, n as u64);
        }
        for (id, name) in [
            ("gone", "gone-v0.epub"),
            ("open", "open-v0.epub"),
            ("d2", "d2-old.epub"),
        ] {
            let mut info = Info::default();
            info.identifier = id.into();
            info.file.path = name.into();
            info.reader = Some(ReaderInfo::default());
            lib.add_document(info);
        }
        // Imported by Plato from the EPUB's own metadata before the sync could add it.
        let mut imported = Info::default();
        imported.identifier = "urn:uuid:x".into();
        imported.title = "From the EPUB".into();
        imported.file.path = "d1-v1.epub".into();
        lib.add_document(imported);
        // Imported by hand: not a reader-hub document.
        let mut book = Info::default();
        book.identifier = "isbn".into();
        book.file.path = "book.epub".into();
        lib.add_document(book);

        let plan = NativePlan {
            apply_status: vec![("d1".into(), LocalStatus::Finished)],
            apply_position: vec![("d1".into(), 500, 1000), ("d2".into(), 500, 1000)],
            ..NativePlan::default()
        };
        apply(&mut lib, &plan, &m, Some("open"));

        let d1 = entry(&lib, "d1-v1.epub").expect("d1 added");
        assert_eq!(d1.title, "First");
        assert_eq!(d1.simple_status(), SimpleStatus::Finished);
        let r = d1.reader.as_ref().unwrap();
        assert_eq!((r.current_page, r.pages_count), (500, 1000));
        // The new version keeps the old one's reading state, then the server's position.
        let d2 = entry(&lib, "d2-v2.epub").expect("d2 added");
        assert_eq!(d2.simple_status(), SimpleStatus::Reading);
        assert_eq!(d2.reader.as_ref().unwrap().current_page, 500);
        assert!(entry(&lib, "d2-old.epub").is_none());
        assert!(!lib.home.join("d2-old.epub").exists());
        assert!(entry(&lib, "gone-v0.epub").is_none());
        assert!(!lib.home.join("gone-v0.epub").exists());
        assert!(entry(&lib, "open-v0.epub").is_some(), "deleted once closed");
        assert!(entry(&lib, "book.epub").is_some());

        lib.sort(crate::metadata::SortMethod::Rank, false);
        let (files, _) = lib.list(lib.home.join("Readeck unread"), None, false);
        let titles: Vec<&str> = files.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Second", "First"]);

        let docs = local_docs(&lib, &m);
        assert_eq!(docs.len(), 2);
        assert_eq!(
            (docs[0].id.as_str(), docs[0].status),
            ("d1", LocalStatus::Finished)
        );
        assert_eq!(
            docs[1],
            NativeDoc {
                id: "d2".into(),
                version: "v2".into(),
                status: LocalStatus::Reading,
                offset: Some(500),
                lost: false
            }
        );
        assert_eq!(
            document_id(&lib, Path::new("d2-v2.epub")).as_deref(),
            Some("d2")
        );
        assert_eq!(document_id(&lib, Path::new("book.epub")), None);
    }

    /// The list set aside, its books come back by the sync or by an import: none is told unread.
    #[test]
    fn books_back_after_a_lost_list_are_not_unread() {
        for by_import in [false, true] {
            let (home, mut lib) = library("lost-list");
            let m = manifest();
            copy(&lib, "d1-v1.epub", 0);
            let mut info = super::info_from_manifest_document(&m.documents[0]);
            let note = Annotation {
                note: "n".into(),
                text: "t".into(),
                ..Default::default()
            };
            info.reader = Some(ReaderInfo {
                current_page: 900,
                bookmarks: [12].into(),
                annotations: vec![note],
                ..Default::default()
            });
            lib.add_document(info);
            lib.flush();
            // What the client knows before the loss.
            let held = BTreeMap::from([("d1".to_string(), "v1".to_string())]);
            let mut state = ClientState::default();
            adopt(&mut state, &[], m.clone(), &held, &[]);
            state.docs.get_mut("d1").unwrap().local.status = LocalStatus::Reading;

            fs::write(lib.home.join(METADATA_FILENAME), "{").unwrap();
            let mut lib = Library::new(&home).unwrap();
            if by_import {
                lib.import(&ImportSettings::default());
            }
            apply(&mut lib, &NativePlan::default(), &m, None);
            let docs: Vec<LocalDoc> = local_docs(&lib, &m)
                .into_iter()
                .map(|d| LocalDoc {
                    id: d.id,
                    status: d.status,
                    position: None,
                })
                .collect();
            record_local(&mut state, &docs);
            let queued: Vec<&Kind> = state.queue.iter().map(|u| &u.kind).collect();
            assert!(queued.is_empty(), "by import: {by_import}: {queued:?}");
            lib.flush();
            let lib = Library::new(&home).unwrap();
            let r = entry(&lib, "d1-v1.epub").unwrap().reader.clone().unwrap();
            assert_eq!((r.current_page, r.bookmarks.len()), (900, 1));
            assert_eq!(
                (&*r.annotations[0].note, &*r.annotations[0].text),
                ("n", "t")
            );
        }
    }

    /// A list set aside, then a new version of a book being read: the old file, which the list
    /// lost or holds under the EPUB's identifier, hands its state over.
    #[test]
    fn a_new_version_after_a_lost_list_takes_over_the_old_state() {
        const OLD: &str = "d1-000000000001.epub";
        const NEW: &str = "d1-000000000002.epub";
        for by_import in [false, true] {
            let (home, mut lib) = library("lost-list-new-version");
            let mut m = manifest();
            m.documents[0].file = "000000000001".into();
            copy(&lib, OLD, 0);
            let mut info = super::info_from_manifest_document(&m.documents[0]);
            let note = Annotation {
                note: "n".into(),
                ..Default::default()
            };
            info.reader = Some(ReaderInfo {
                current_page: 900,
                annotations: vec![note],
                ..Default::default()
            });
            lib.add_document(info);
            lib.flush();
            let held = |v: &str| BTreeMap::from([("d1".to_string(), v.to_string())]);
            let mut state = ClientState::default();
            adopt(&mut state, &[], m.clone(), &held("000000000001"), &[]);
            state.docs.get_mut("d1").unwrap().local.status = LocalStatus::Reading;

            fs::write(lib.home.join(METADATA_FILENAME), "{").unwrap();
            let mut lib = Library::new(&home).unwrap();
            if by_import {
                lib.import(&ImportSettings::default());
            }
            m.documents[0].file = "000000000002".into();
            copy(&lib, NEW, 1);
            adopt(&mut state, &[], m.clone(), &held("000000000002"), &[]);
            apply(&mut lib, &NativePlan::default(), &m, None);
            let docs: Vec<LocalDoc> = local_docs(&lib, &m)
                .into_iter()
                .map(|d| LocalDoc {
                    id: d.id,
                    status: d.status,
                    position: None,
                })
                .collect();
            record_local(&mut state, &docs);
            let queued: Vec<&Kind> = state.queue.iter().map(|u| &u.kind).collect();
            assert!(queued.is_empty(), "by import: {by_import}: {queued:?}");
            let r = entry(&lib, NEW)
                .unwrap()
                .reader
                .clone()
                .expect("no reading state");
            assert_eq!((r.current_page, &*r.annotations[0].note), (900, "n"));
            assert!(
                entry(&lib, OLD).is_none() && !lib.home.join(OLD).exists(),
                "by import: {by_import}"
            );
        }
    }

    /// Neither a test book nor a longer identifier's file is taken for an old version.
    #[test]
    fn only_a_version_of_the_document_is_taken_for_an_old_one() {
        let (_home, mut lib) = library("claim-others");
        let m = manifest();
        let others = [
            "d1-test.epub",
            "d1-x-000000000001.epub",
            "d1-0000000000012.epub",
            "d10-000000000001.epub",
        ];
        for (n, name) in others.iter().enumerate() {
            copy(&lib, name, n as u64);
        }
        copy(&lib, "d1-v1.epub", 10);
        apply(&mut lib, &NativePlan::default(), &m, None);
        for name in others {
            assert!(lib.home.join(name).exists(), "{name} removed");
            assert!(entry(&lib, name).is_none(), "{name} claimed");
        }
    }

    const HUB_ID: &str = "0123456789abcdef0123456789abcdef";

    /// A manifest whose first document is named as reader-hub names its own, at `version`.
    fn hub_manifest(version: &str) -> Reply {
        let mut m = manifest();
        (m.documents[0].id, m.documents[0].file) = (HUB_ID.into(), version.into());
        m
    }

    /// A list set aside and rebuilt by an import, then the book opened before any sync.
    #[test]
    fn a_reimported_book_being_read_stays_until_closed() {
        let old = format!("{HUB_ID}-000000000001.epub");
        let new = format!("{HUB_ID}-000000000002.epub");
        let (home, mut lib) = library("reimported-open");
        copy(&lib, &old, 0);
        lib.import(&ImportSettings::default());
        lib.sync_reader_info(
            &old,
            &ReaderInfo {
                current_page: 900,
                ..Default::default()
            },
        );
        lib.flush();
        fs::write(home.join(METADATA_FILENAME), "{").unwrap();
        let mut lib = Library::new(&home).unwrap();
        lib.import(&ImportSettings::default());
        assert!(
            is_ours(entry(&lib, &old).unwrap()),
            "its menu would offer to remove it"
        );
        let open = document_id(&lib, Path::new(&old));
        assert_eq!(open.as_deref(), Some(HUB_ID));

        let m = hub_manifest("000000000002");
        copy(&lib, &new, 1);
        apply(&mut lib, &NativePlan::default(), &m, open.as_deref());
        assert!(lib.home.join(&old).exists(), "removed while open");
        lib.sync_reader_info(
            &old,
            &ReaderInfo {
                current_page: 950,
                ..Default::default()
            },
        );
        assert_eq!(local_docs(&lib, &m)[0].offset, Some(950));
        apply(&mut lib, &NativePlan::default(), &m, None);
        assert_eq!(
            entry(&lib, &new)
                .unwrap()
                .reader
                .as_ref()
                .unwrap()
                .current_page,
            950
        );
        assert!(!lib.home.join(&old).exists());
    }

    /// A new version downloaded, the power cut before `apply`: the startup's import lists it
    /// without a reading state.
    #[test]
    fn an_imported_new_version_takes_over_the_old_state() {
        let old = format!("{HUB_ID}-000000000001.epub");
        let new = format!("{HUB_ID}-000000000002.epub");
        let (_home, mut lib) = library("imported-new-version");
        let m = hub_manifest("000000000001");
        copy(&lib, &old, 0);
        let mut info = super::info_from_manifest_document(&m.documents[0]);
        info.reader = Some(ReaderInfo {
            current_page: 900,
            ..Default::default()
        });
        lib.add_document(info);
        let mut state = ClientState::default();
        adopt(
            &mut state,
            &[],
            m,
            &BTreeMap::from([(HUB_ID.to_string(), "000000000001".to_string())]),
            &[],
        );
        state.docs.get_mut(HUB_ID).unwrap().local.status = LocalStatus::Reading;
        copy(&lib, &new, 1);
        lib.import(&ImportSettings::default());

        let m = hub_manifest("000000000002");
        let docs: Vec<LocalDoc> = local_docs(&lib, &m)
            .into_iter()
            .map(|d| LocalDoc {
                id: d.id,
                status: d.status,
                position: None,
            })
            .collect();
        record_local(&mut state, &docs);
        let queued: Vec<&Kind> = state.queue.iter().map(|u| &u.kind).collect();
        assert!(queued.is_empty(), "{queued:?}");
        apply(&mut lib, &NativePlan::default(), &m, Some(HUB_ID));
        lib.sync_reader_info(
            &old,
            &ReaderInfo {
                current_page: 950,
                ..Default::default()
            },
        );
        assert_eq!(
            local_docs(&lib, &m)[0].offset,
            Some(950),
            "what is read while open"
        );
        apply(&mut lib, &NativePlan::default(), &m, None);
        assert_eq!(
            entry(&lib, &new)
                .unwrap()
                .reader
                .as_ref()
                .expect("state lost")
                .current_page,
            950
        );
        assert!(!lib.home.join(&old).exists());
    }

    /// Version 1 being read, version 2 imported without a state, the manifest already at a
    /// version 3 not on disk: whatever the order of the list.
    #[test]
    fn the_old_version_holding_the_state_is_the_one_read() {
        for reversed in [false, true] {
            let (_home, mut lib) = library("old-versions-order");
            let mut versions = vec![("000000000001", Some(900)), ("000000000002", None)];
            if reversed {
                versions.reverse();
            }
            for (version, page) in versions {
                add_version(&mut lib, version, page);
            }
            let doc = &local_docs(&lib, &hub_manifest("000000000003"))[0];
            assert_eq!(
                (doc.status, doc.offset),
                (LocalStatus::Reading, Some(900)),
                "reversed: {reversed}"
            );
            assert_eq!(doc.version, "000000000001");
        }
    }

    /// Whichever version's state is unreadable, and even known by its name alone, the document
    /// is not told unread.
    #[test]
    fn an_unreadable_state_of_any_version_is_told_as_lost() {
        let (v1, v2) = ("000000000001", "000000000002");
        // (versions listed, the one whose state is unreadable, listed without identifier)
        let cases: [(&[(&str, Option<usize>)], usize, bool); 5] = [
            (&[(v1, Some(900)), (v2, None)], 0, false),
            (&[(v2, None), (v1, Some(900))], 1, false),
            (&[(v1, Some(900))], 0, false),
            (&[(v1, Some(900)), (v2, Some(10))], 1, false),
            (&[(v1, Some(900))], 0, true),
        ];
        for (n, (versions, unreadable, by_name)) in cases.into_iter().enumerate() {
            let (home, mut lib) = library("lost-version");
            for &(version, page) in versions {
                add_version(&mut lib, version, page);
            }
            if by_name {
                lib.db.values_mut().for_each(|info| info.identifier.clear());
                lib.has_db_changed = true;
            }
            lib.flush();
            let fp = lib.paths[Path::new(&file_name(HUB_ID, versions[unreadable].0))];
            fs::write(
                home.join(READING_STATES_DIRNAME).join(format!("{fp}.json")),
                "{",
            )
            .unwrap();
            let lib = Library::new(&home).unwrap();
            assert!(local_docs(&lib, &hub_manifest(v2))[0].lost, "case {n}");
        }
    }

    /// A version of `HUB_ID`'s document listed, read at `page` if given.
    fn add_version(lib: &mut Library, version: &str, page: Option<usize>) {
        let name = file_name(HUB_ID, version);
        copy(lib, &name, version.parse().unwrap());
        let mut info = super::info_from_manifest_document(&hub_manifest(version).documents[0]);
        info.reader = page.map(|current_page| ReaderInfo {
            current_page,
            ..Default::default()
        });
        lib.add_document(info);
    }

    /// A new version downloaded, the power cut before `apply`, then the new one read before
    /// the first sync: what was written in the old one joins it.
    #[test]
    fn a_new_version_read_before_the_sync_takes_over_what_was_written() {
        let old = format!("{HUB_ID}-000000000001.epub");
        let new = format!("{HUB_ID}-000000000002.epub");
        let (home, mut lib) = library("written-taken-over");
        let note = |note: &str, at: usize| Annotation {
            note: note.into(),
            selection: [TextLocation::Dynamic(at), TextLocation::Dynamic(at + 1)],
            ..Default::default()
        };
        add_version(&mut lib, "000000000001", Some(900));
        let mut reader = entry(&lib, &old).unwrap().reader.clone().unwrap();
        reader.finished = true;
        reader.annotations = vec![note("old", 1), note("both", 2)];
        reader.bookmarks = [12, 30].into();
        reader.page_names = [(12, "old".to_string()), (30, "old".to_string())].into();
        lib.sync_reader_info(&old, &reader);
        add_version(&mut lib, "000000000002", Some(10));
        let mut reader = entry(&lib, &new).unwrap().reader.clone().unwrap();
        reader.annotations = vec![note("both", 2), note("new", 3)];
        reader.bookmarks = [12, 40].into();
        reader.page_names = [(12, "new".to_string())].into();
        lib.sync_reader_info(&new, &reader);
        lib.flush();

        let m = hub_manifest("000000000002");
        apply(&mut lib, &NativePlan::default(), &m, Some(HUB_ID));
        assert!(lib.home.join(&old).exists(), "removed while open");
        apply(&mut lib, &NativePlan::default(), &m, None);
        assert!(!lib.home.join(&old).exists());

        let lib = Library::new(&home).unwrap();
        let r = entry(&lib, &new).unwrap().reader.as_ref().unwrap();
        let mut notes: Vec<&str> = r.annotations.iter().map(|a| a.note.as_str()).collect();
        notes.sort_unstable();
        assert_eq!(notes, ["both", "new", "old"]);
        assert_eq!(r.bookmarks, [12, 30, 40].into());
        assert_eq!(
            r.page_names,
            [(12, "new".to_string()), (30, "old".to_string())].into()
        );
        assert_eq!((r.current_page, r.finished), (10, false));
    }

    /// Two old versions left: the new one, added by the sync, keeps what both hold.
    #[test]
    fn a_new_version_takes_over_what_every_old_one_holds() {
        let (_home, mut lib) = library("written-every-version");
        for (version, page) in [("000000000001", 3), ("000000000002", 5)] {
            add_version(&mut lib, version, Some(page));
            let name = file_name(HUB_ID, version);
            let mut reader = entry(&lib, &name).unwrap().reader.clone().unwrap();
            reader.bookmarks = [page].into();
            lib.sync_reader_info(&name, &reader);
        }
        let new = file_name(HUB_ID, "000000000003");
        copy(&lib, &new, 3);
        apply(
            &mut lib,
            &NativePlan::default(),
            &hub_manifest("000000000003"),
            None,
        );
        let r = entry(&lib, &new).unwrap().reader.as_ref().unwrap();
        assert_eq!(r.bookmarks, [3, 5].into());
    }

    /// The old version goes only once the state the new one took over is written.
    #[test]
    fn the_old_version_stays_until_its_state_is_written_for_the_new_one() {
        use std::os::unix::fs::PermissionsExt;
        let old = format!("{HUB_ID}-000000000001.epub");
        let new = format!("{HUB_ID}-000000000002.epub");
        for by_hand in [false, true] {
            for disk_full in [false, true] {
                let case = format!("imported: {by_hand}, write fails: {disk_full}");
                let (home, mut lib) = library("written-before-removal");
                add_version(&mut lib, "000000000001", Some(900));
                lib.flush();
                copy(&lib, &new, 2);
                if by_hand {
                    lib.import(&ImportSettings::default());
                }
                let states = home.join(READING_STATES_DIRNAME);
                let mode = |m| fs::set_permissions(&states, fs::Permissions::from_mode(m)).unwrap();
                if disk_full {
                    mode(0o500);
                }
                // Nothing flushes after: the power is cut.
                apply(
                    &mut lib,
                    &NativePlan::default(),
                    &hub_manifest("000000000002"),
                    None,
                );
                mode(0o700);
                let mut lib = Library::new(&home).unwrap();
                lib.import(&ImportSettings::default());
                let kept = if disk_full { &old } else { &new };
                let reader = entry(&lib, kept).and_then(|info| info.reader.as_ref());
                assert_eq!(reader.map(|r| r.current_page), Some(900), "{case}");
                assert_eq!(lib.home.join(&old).exists(), disk_full, "{case}");
            }
        }
    }
}
