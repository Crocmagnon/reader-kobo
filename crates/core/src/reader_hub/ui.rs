//! The UI thread's side of the sync: what Plato's main loop and home view call.

use super::adapters::package::Trial;
use super::adapters::plato;
use super::adapters::store::{JsonFileStore, Taken, STATE_FILE};
use super::domain::ports::StateStore;
use super::domain::types::{Choice, NativePlan, Reply};
use super::domain::update::Offer;
use super::worker::{self, Command, Notice, Proposal, StatusLine, UpdateNotice};
use crate::context::Context;
use crate::document::BYTES_PER_PAGE;
use crate::framebuffer::UpdateMode;
use crate::helpers::MutexExt;
use crate::library::Library;
use crate::metadata::{Info, SortMethod};
use crate::notices::Notices;
use crate::settings::{LibrarySettings, Settings};
use crate::view::common::{locate, locate_by_id};
use crate::view::dialog::Dialog;
use crate::view::intermission::Intermission;
use crate::view::reader::Reader;
use crate::view::{EntryId, Event, Hub, RenderData, RenderQueue, View, ViewId};
use crate::wifi::{Action, Lease, Radio, Use, WifiManager};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Instant;

pub struct Session {
    tx: Sender<Command>,
    library_path: PathBuf,
    status: Option<StatusLine>,
    manifest: Option<Reply>,
    open: worker::Open,
    /// The network use of the sync waiting for Wi-Fi.
    wifi: Lease,
    /// The update of reader-kobo last found, if worth installing.
    offer: Option<Offer>,
    /// The last version an automatic check announced: once per version.
    announced: Option<String>,
    /// A sync asked from the reader waits for its `ManualDone`.
    reader_sync: bool,
    /// The position received for the open book, to show once nothing covers it.
    pending: Option<Proposal>,
    /// The position in the question box, as long as the box is in the reader.
    shown: Option<Proposal>,
    /// Document and revision of the last answer, a silent adoption included.
    answered: Option<(String, i64)>,
    /// The last number given to a sync started by going to sleep, waking up or opening a book.
    last_seq: u32,
    /// The number of the sync started by a wake-up or an opening, while its end is still to tell.
    untold: Option<u32>,
    /// The number of the last `NativePlan` the library received.
    applied: u32,
    /// What it took of them, as recorded for the worker.
    taken: Taken,
}

/// With `[reader-hub]`, declares its library, never saved to `Settings.toml`. Called by Plato
/// and the emulator right after loading the settings, so that a saved selection of that
/// library stays valid.
pub fn declare_library(settings: &mut Settings) {
    let Some(rh) = &settings.reader_hub else {
        return;
    };
    if !settings.libraries.iter().any(|l| l.path == rh.library_path) {
        settings.libraries.push(LibrarySettings {
            name: "Reader hub".to_string(),
            path: rh.library_path.clone(),
            sort_method: SortMethod::Rank,
            transient: true,
            ..Default::default()
        });
    }
}

/// Without `[reader-hub]`, does nothing. Otherwise starts the worker, and syncs if its library
/// is selected.
pub fn start(context: &mut Context, hub: &Sender<Event>) {
    let Some(rh) = context.settings.reader_hub.clone() else {
        return;
    };
    if let Err(e) = fs::create_dir_all(&rh.library_path) {
        eprintln!(
            "reader-hub: can't create {}: {}",
            rh.library_path.display(),
            e
        );
    }
    // The last manifest, to show the libraries before (or without) a sync.
    let manifest = JsonFileStore {
        path: rh.library_path.join(STATE_FILE),
    }
    .load()
    .manifest;
    let hub = hub.clone();
    let library_path = rh.library_path.clone();
    let open = worker::Open::default();
    let tx = worker::spawn(rh, installed_dir(), open.clone(), move |n| {
        hub.send(Event::ReaderHub(n)).ok();
    });
    context.reader_hub = Some(Session {
        tx,
        library_path,
        status: None,
        manifest,
        open,
        wifi: Lease::default(),
        offer: None,
        announced: None,
        reader_sync: false,
        pending: None,
        shown: None,
        answered: None,
        last_seq: 0,
        untold: None,
        applied: 0,
        taken: Taken::default(),
    });
    library_loaded(context);
}

/// The directory of the running reader-kobo: Plato's working directory (`plato.sh` runs it from
/// there), or `READER_KOBO_DIR`, for the emulator.
fn installed_dir() -> PathBuf {
    std::env::var_os("READER_KOBO_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
}

/// The session, if the selected library is the reader-hub one.
fn active(context: &Context) -> Option<&Session> {
    context
        .reader_hub
        .as_ref()
        .filter(|s| s.library_path == context.library.home)
}

pub fn is_active(context: &Context) -> bool {
    active(context).is_some()
}

/// `info`, a book of the selected library, is one that the sync manages.
pub fn is_synced(context: &Context, info: &Info) -> bool {
    is_active(context) && plato::is_ours(info)
}

/// The selected library just changed: if it is the reader-hub one, show its libraries and sync.
pub fn library_loaded(context: &mut Context) {
    let Some(s) = active(context) else { return };
    let dirs = s.manifest.as_ref().map(plato::virtual_dirs);
    context.library.set_virtual_dirs(dirs);
    sync(context, false);
}

/// Records the local reading states, then syncs. `manual`: asked by the reader from the menu.
pub fn sync(context: &Context, manual: bool) {
    let Some(s) = active(context) else { return };
    snapshot(s, &context.library);
    // The automatic right, even for a manual sync: it decides whether a failure pauses.
    let may_ask_wifi = context.wifi.may_switch_on(Use::Automatic);
    s.tx.send(Command::Sync {
        manual,
        may_ask_wifi,
    })
    .ok();
}

/// Whether the reader-hub library is selected and one of its books is open.
pub fn book_open(context: &Context) -> bool {
    active(context).is_some_and(|s| s.open.locked().book.is_some())
}

/// A manual sync asked from the reader, which tells how it ended.
pub fn sync_from_reader(context: &mut Context) {
    sync(context, true);
    if let Some(s) = context.reader_hub.as_mut() {
        s.reader_sync = true;
    }
}

/// The Wi-Fi mode changed: lifts the pause, and syncs if the new mode allows it.
pub fn mode_changed(context: &Context) {
    if let Some(s) = &context.reader_hub {
        let may_ask_wifi = context.wifi.may_switch_on(Use::Automatic);
        s.tx.send(Command::ModeChanged { may_ask_wifi }).ok();
    }
}

/// The status line menu's sync entry: it also lifts the pause.
pub fn sync_label(context: &Context) -> &'static str {
    match active(context).and_then(|s| s.status.as_ref()) {
        Some(StatusLine::Paused(_)) => "Synchroniser et reprendre",
        _ => "Synchroniser",
    }
}

/// The status line menu's update entry.
pub fn update_label(context: &Context) -> String {
    match active(context).and_then(|s| s.offer.as_ref()) {
        Some(o) => format!("Mettre à jour ({})", o.version()),
        None => "Mises à jour".to_string(),
    }
}

/// What to show the reader about an update.
#[derive(Debug, Clone, PartialEq)]
pub enum Prompt {
    Notify(String),
    /// Asks before installing.
    Confirm(String),
    /// Shows this while Plato restarts for the supervisor to switch versions.
    Restart(String),
}

impl Prompt {
    pub fn show(self, view: &mut dyn View, rq: &mut RenderQueue, context: &mut Context) {
        match self {
            Prompt::Notify(text) => context.notices.push(text),
            // Plato is about to restart: no time to take turns.
            Prompt::Restart(text) => context.notices.replace_all(text),
            Prompt::Confirm(text) => {
                let event = Some(Event::Select(EntryId::ReaderHubInstall));
                let dialog = Dialog::new(ViewId::UpdateDialog, event, text, context);
                rq.add(RenderData::new(
                    dialog.id(),
                    *dialog.rect(),
                    UpdateMode::Gui,
                ));
                view.children_mut().push(Box::new(dialog));
            }
        }
    }
}

fn confirm(offer: &Offer) -> Prompt {
    let mb = format!("{:.1}", offer.size() as f64 / 1e6).replace('.', ",");
    Prompt::Confirm(format!(
        "Mettre à jour {} → {} ({mb} Mo) ?",
        super::VERSION,
        offer.version()
    ))
}

/// The update entry was selected: syncs and checks, then asks to install what reader-hub offers
/// now. The update found earlier may be outdated: checks run at most once a day.
pub fn update_selected(context: &Context) {
    if let Some(s) = active(context) {
        s.update_selected(&context.library, context.wifi.may_switch_on(Use::Automatic));
    }
}

impl Session {
    fn waking(&mut self, library: &Library, may_ask_wifi: bool) {
        if self.library_path != library.home || self.open.locked().book.is_none() {
            return;
        }
        let seq = self.light_sync(library, may_ask_wifi);
        self.untold = Some(seq);
        eprintln!("reader-hub: woken with a book open: starting sync {seq}");
    }

    /// Records the reading states of the reader-hub library, `library` being the selected one,
    /// and starts a sync without downloads: its number.
    fn light_sync(&mut self, library: &Library, may_ask_wifi: bool) -> u32 {
        self.last_seq += 1;
        self.untold = None;
        if self.library_path == library.home {
            snapshot(self, library);
        } else {
            match Library::new(&self.library_path) {
                Ok(library) => snapshot(self, &library),
                Err(e) => eprintln!("reader-hub: can't load the library: {:#}", e),
            }
        }
        self.tx
            .send(Command::Sleep {
                seq: self.last_seq,
                may_ask_wifi,
            })
            .ok();
        self.last_seq
    }

    /// Records what the library, now on disk, took of `plan`, if it had anything to take.
    fn record_taken(&mut self, plan: &NativePlan, skipped: Vec<String>) {
        if plan.documents().next().is_some() {
            self.taken
                .record(&self.library_path, plan.number, plan.documents(), skipped);
        }
    }

    /// A book the reply just put back in the list may have an unreadable state, and be opened
    /// before the next sync reads the library: the worker must not record it meanwhile.
    fn tell_lost(&self, library: &Library) {
        let Some(m) = &self.manifest else { return };
        if !library.has_unread_states() {
            return;
        }
        let docs: Vec<_> = plato::local_docs(library, m)
            .into_iter()
            .filter(|d| d.lost)
            .collect();
        if !docs.is_empty() {
            self.tx
                .send(Command::Snapshot {
                    docs,
                    applied: self.applied,
                })
                .ok();
        }
    }

    fn update_selected(&self, library: &Library, may_ask_wifi: bool) {
        snapshot(self, library);
        self.tx
            .send(Command::Update {
                install: None,
                may_ask_wifi,
            })
            .ok();
    }
}

/// The installation was confirmed: syncs, then installs.
pub fn install(context: &Context) {
    let Some(s) = active(context) else { return };
    let Some(offer) = s.offer.clone() else { return };
    snapshot(s, &context.library);
    let may_ask_wifi = context.wifi.may_switch_on(Use::Automatic);
    s.tx.send(Command::Update {
        install: Some(offer),
        may_ask_wifi,
    })
    .ok();
}

fn update_sync_line(view: &mut dyn View, rq: &mut RenderQueue, context: &Context) {
    if let Some(reader) = view.downcast_mut::<Reader>() {
        reader.update_sync_line(rq, context);
    }
}

/// What the main loop does before dispatching `evt`, whatever the view: records the status of the
/// sync and shows it on the sync line of a book, shows the prompts of update notices (the home view
/// then updates its status line), installs once confirmed, keeps the position received for the open
/// book, and tells how a sync asked from the reader (`ManualDone`), or that of a wake-up
/// (`SleepDone`) or of a book opening (`OpenDone`), ended, unless a sync line does or a position
/// question is pending or on screen.
/// Nothing is drawn over the sleep screen: the status line keeps the update found.
pub fn on_app_event(
    evt: &Event,
    view: &mut dyn View,
    hub: &Hub,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    match evt {
        Event::ReaderHub(Notice::Update(update)) => {
            let prompt = on_update(context, update);
            // It names the update found.
            update_sync_line(view, rq, context);
            let Some(prompt) = prompt else { return };
            // Plato's restart saves the reading position, even asleep.
            if matches!(prompt, Prompt::Restart(_)) {
                hub.send(Event::Select(EntryId::Restart)).ok();
            }
            if locate::<Intermission>(view).is_some() {
                eprintln!("reader-hub: update: not shown while asleep: {prompt:?}");
                return;
            }
            prompt.show(view, rq, context);
        }
        Event::ReaderHub(Notice::Status(line)) => {
            let Some(s) = context.reader_hub.as_mut() else {
                return;
            };
            s.status = Some(line.clone());
            update_sync_line(view, rq, context);
        }
        Event::Select(EntryId::ReaderHubInstall) => install(context),
        Event::ReaderHub(Notice::Proposed(proposal)) => {
            if let Some(s) = context.reader_hub.as_mut() {
                if s.open.locked().book.as_ref() == Some(&proposal.candidate.id) {
                    s.pending = Some(proposal.clone());
                }
            }
        }
        Event::ReaderHub(Notice::ManualDone(status)) => {
            let Some(s) = context.reader_hub.as_mut() else {
                return;
            };
            if std::mem::take(&mut s.reader_sync) {
                // Even for the sync of a wake-up or an opening, joined by this one.
                s.untold = None;
                tell_end(s, status, view, &mut context.notices);
            }
        }
        Event::ReaderHub(Notice::SleepDone(seq, status)) => {
            tell_untold(context, *seq, Some(status), view);
        }
        Event::ReaderHub(Notice::OpenDone(seq, status)) => {
            tell_untold(context, *seq, status.as_ref(), view);
        }
        _ => {}
    }
}

/// Tells how the sync `seq` ended, if it is the one waited for.
fn tell_untold(context: &mut Context, seq: u32, status: Option<&StatusLine>, view: &dyn View) {
    let Some(s) = context.reader_hub.as_mut() else {
        return;
    };
    if s.untold.take_if(|untold| *untold == seq).is_none() {
        return;
    }
    // The others mean that no sync took place: paused, or no network or Wi-Fi.
    if let Some(
        status @ (StatusLine::SyncedAt(..)
        | StatusLine::Unreachable
        | StatusLine::Unauthorized
        | StatusLine::SaveRefused(_)),
    ) = status
    {
        tell_end(s, status, view, &mut context.notices);
    }
}

/// Shows how a sync ended, unless the position question or the sync line of the book tells
/// enough, or the sleep screen covers it.
fn tell_end(s: &Session, status: &StatusLine, view: &dyn View, notices: &mut Notices) {
    let asking = s.pending.is_some() || s.shown.is_some();
    let told = view
        .downcast_ref::<Reader>()
        .is_some_and(|r| r.sync_line().is_some());
    if !asking && !told && locate::<Intermission>(view).is_none() {
        notices.push(status.to_string());
    }
}

/// Whether the connection being made is for the sync of a wake-up or an opening, whose end is
/// told instead.
pub fn awaits_untold_sync(context: &Context) -> bool {
    context
        .reader_hub
        .as_ref()
        .is_some_and(|s| s.untold.is_some())
}

/// Called by the main loop before rendering: asks about the position received for the book on
/// screen, or adopts it if it is on the displayed page. It waits while anything but bars and
/// notifications covers the book.
pub fn show_question(view: &mut dyn View, rq: &mut RenderQueue, context: &mut Context) {
    let dialog = locate_by_id(view, ViewId::PositionDialog);
    let Some(reader) = view.downcast_mut::<Reader>().filter(|r| !r.is_ephemeral()) else {
        return;
    };
    let Some(s) = context.reader_hub.as_mut() else {
        return;
    };
    if dialog.is_none() {
        // An answer takes `shown` before the box closes.
        if let Some(p) = s.shown.take() {
            eprintln!(
                "reader-hub: position question for {} at revision {} closed without an answer",
                p.candidate.id, p.candidate.position_rev,
            );
        }
    }
    if !reader.shows_book() {
        return;
    }
    let Some(proposal) = s.pending.take() else {
        return;
    };
    let current_page = reader.location().1;
    let mut received = None;
    let question = next_question(
        Some((&proposal.candidate.id, proposal.candidate.position_rev)),
        s.shown.as_ref().map(|p| p.candidate.position_rev),
        s.answered.as_ref().map(|(id, rev)| (id.as_str(), *rev)),
        s.open.locked().book.as_deref(),
        current_page,
        || {
            let start = Instant::now();
            // Timed to know whether it holds up the reading.
            let place = received.insert(reader.place(proposal.offset));
            eprintln!(
                "reader-hub: received position located in {} ms",
                start.elapsed().as_millis()
            );
            place.page
        },
    );
    // Without a question, the received position was not even located.
    let Some(received) = received.filter(|_| question != Question::None) else {
        return;
    };
    // The box of an older position.
    s.shown = None;
    let here = reader.place(current_page);
    if let Some(index) = dialog {
        rq.add(RenderData::expose(
            *view.child(index).rect(),
            UpdateMode::Gui,
        ));
        view.children_mut().remove(index);
    }
    if question == Question::Adopt {
        s.answered = Some((
            proposal.candidate.id.clone(),
            proposal.candidate.position_rev,
        ));
        if let Some(reader) = view.downcast_mut::<Reader>() {
            reader.keep_received(proposal.offset, context);
        }
        if let Some(s) = &context.reader_hub {
            s.tx.send(Command::Adopt(proposal)).ok();
        }
        return;
    }
    eprintln!(
        "reader-hub: position question shown for {} at revision {}",
        proposal.candidate.id, proposal.candidate.position_rev,
    );
    s.shown = Some(proposal);
    let lines = vec![
        "Position plus récente trouvée".to_string(),
        String::new(),
        format!("Ici : {}", here.label),
        format!("Reçue : {}", received.label),
    ];
    let button = |label: &str, choice| {
        (
            label.to_string(),
            Event::Select(EntryId::ReaderHubPosition(choice)),
        )
    };
    let dialog = Dialog::choice(
        ViewId::PositionDialog,
        lines,
        button("Rester ici", Choice::Stay),
        button("Y aller", Choice::Go),
        context,
    );
    rq.add(RenderData::new(
        dialog.id(),
        *dialog.rect(),
        UpdateMode::Gui,
    ));
    view.children_mut().push(Box::new(dialog));
}

/// Takes the position asked about, its answer not sent yet: the page must be on disk first.
pub fn answer(context: &mut Context) -> Option<Proposal> {
    let s = context.reader_hub.as_mut()?;
    let proposal = s.shown.take()?;
    s.answered = Some((
        proposal.candidate.id.clone(),
        proposal.candidate.position_rev,
    ));
    Some(proposal)
}

pub fn send_answer(context: &Context, proposal: Proposal, choice: Choice) {
    if let Some(s) = &context.reader_hub {
        s.tx.send(Command::Answer(proposal, choice)).ok();
    }
}

/// Records an update notice; what to show.
fn on_update(context: &mut Context, notice: &UpdateNotice) -> Option<Prompt> {
    let s = context.reader_hub.as_mut()?;
    match notice {
        UpdateNotice::Checked { offer, manual } => {
            s.offer = offer.clone();
            match (offer, manual) {
                (Some(o), true) => Some(confirm(o)),
                (Some(o), false) if s.announced.as_deref() != Some(o.version()) => {
                    s.announced = Some(o.version().to_string());
                    Some(Prompt::Notify(format!(
                        "reader-kobo {} est disponible.",
                        o.version()
                    )))
                }
                (None, true) => Some(Prompt::Notify(format!(
                    "reader-kobo est à jour ({}).",
                    super::VERSION
                ))),
                _ => None,
            }
        }
        UpdateNotice::Failed(e) => Some(Prompt::Notify(format!("Mise à jour impossible : {e}."))),
        UpdateNotice::Installed(v) => {
            Some(Prompt::Restart(format!("Installation de reader-kobo {v}…")))
        }
    }
}

/// The running version, if on trial after an update: Plato validates it once it has shown its
/// first screen for a while, or as it quits or sleeps.
pub fn trial() -> Option<Trial> {
    let trial = Trial::of(&installed_dir())?;
    eprintln!("reader-hub: update: {} on trial", trial.version());
    Some(trial)
}

/// Whether the running version is on trial: it must then leave alone the files it shares with the
/// previous one and can't read.
pub fn on_trial() -> bool {
    Trial::of(&installed_dir()).is_some()
}

/// What to tell the reader at startup when the launcher or the supervisor rolled an update back
/// just before: they set `PLATO_UPDATE_REFUSED` for this start only.
pub fn rolled_back() -> Option<String> {
    let version = std::env::var("PLATO_UPDATE_REFUSED")
        .ok()
        .filter(|v| !v.is_empty())?;
    eprintln!("reader-hub: update: {version} was rolled back");
    Some(format!(
        "Mise à jour {version} annulée : elle n'a pas démarré."
    ))
}

/// « Ajouter à Readeck »: the worker queues the link, sent with the next sync (started now if
/// the reader-hub library is selected).
pub fn save_link(context: &Context, url: &str) {
    let Some(s) = &context.reader_hub else { return };
    s.tx.send(Command::Save(url.to_string())).ok();
    sync(context, false);
}

fn snapshot(s: &Session, library: &Library) {
    if let Some(m) = &s.manifest {
        s.tx.send(Command::Snapshot {
            docs: plato::local_docs(library, m),
            applied: s.applied,
        })
        .ok();
    }
}

/// A reader is opening the document at `path` (relative to the library): the sync leaves it
/// alone from now on, and asks for its position without holding the opening. Returns what
/// `not_opened` needs if it fails.
pub fn opened(context: &mut Context, path: &Path) -> Option<String> {
    let id = active(context).and_then(|_| plato::document_id(&context.library, path));
    let may_ask_wifi = context.wifi.may_switch_on(Use::Automatic);
    let s = context.reader_hub.as_mut()?;
    let before = s.open.locked().book.clone();
    // At startup the book is declared twice.
    if let Some(id) = id.clone().filter(|id| before.as_ref() != Some(id)) {
        let received = s.open.locked().open(id);
        if received.is_some() {
            s.pending = received;
        }
        snapshot(s, &context.library);
        s.last_seq += 1;
        s.untold = Some(s.last_seq);
        s.tx.send(Command::Opened {
            seq: s.last_seq,
            may_ask_wifi,
        })
        .ok();
    }
    before.filter(|b| Some(b) != id.as_ref())
}

/// The opening failed: `before`, what `opened` returned, is open again.
pub fn not_opened(context: &mut Context, before: Option<String>) {
    if let Some(s) = context.reader_hub.as_mut() {
        s.pending
            .take_if(|p| before.as_ref() != Some(&p.candidate.id));
        s.open.locked().book = before;
        s.untold = None;
    }
}

/// A reader closed, after saving its reading state to the library.
pub fn reader_closed(context: &mut Context) {
    if let Some(s) = context.reader_hub.as_mut() {
        s.open.locked().book.take();
        s.reader_sync = false;
        s.untold = None;
        s.pending = None;
        s.shown = None;
    }
    sync(context, false);
}

/// The device is about to sleep: records the reading states and starts a sleep sync, its number
/// to wait for. `None` without `[reader-hub]`.
pub fn suspending(context: &mut Context) -> Option<u32> {
    let may_ask_wifi = context.wifi.may_switch_on(Use::Automatic);
    Some(
        context
            .reader_hub
            .as_mut()?
            .light_sync(&context.library, may_ask_wifi),
    )
}

/// Whether `[reader-hub]` is set: going to sleep then syncs.
pub fn configured(context: &Context) -> bool {
    context.reader_hub.is_some()
}

/// The device woke up after its radio was switched off. With a reader-hub book open, syncs it as
/// before a sleep, for a position another device sent meanwhile. Nothing waits for its end.
pub fn waking(context: &mut Context) {
    let may_ask_wifi = context.wifi.may_switch_on(Use::Automatic);
    if let Some(s) = context.reader_hub.as_mut() {
        s.waking(&context.library, may_ask_wifi);
    }
}

/// The sleep sync ran out of time: the worker stops waiting for Wi-Fi.
pub fn sleep_limit(context: &Context) {
    if let Some(s) = &context.reader_hub {
        s.tx.send(Command::Expire { at: Instant::now() }).ok();
    }
}

pub fn net_up(context: &Context) {
    if let Some(s) = &context.reader_hub {
        s.tx.send(Command::NetUp {
            may_ask_wifi: context.wifi.may_switch_on(Use::Automatic),
        })
        .ok();
    }
}

/// Starts (`on`) or ends the sync's use of the network for a `WantWifi`; the action to apply.
pub fn want_wifi(context: &mut Context, on: bool, manual: bool) -> Option<Action> {
    let s = context.reader_hub.as_mut()?;
    s.want_wifi(&mut context.wifi, on, manual, Instant::now())
}

impl Session {
    /// The worker asks for Wi-Fi only when it may; a use denied while the device goes to sleep
    /// is only logged. A radio already connected won't report `NetUp` again: the worker gets
    /// it at once and retries.
    fn want_wifi(
        &mut self,
        wifi: &mut WifiManager,
        on: bool,
        manual: bool,
        now: Instant,
    ) -> Option<Action> {
        if !on {
            self.wifi.release(wifi, now);
            return None;
        }
        let use_ = if manual {
            // Asked by the reader: the connection is told as usual.
            self.untold = None;
            Use::Explicit
        } else {
            Use::Automatic
        };
        let action = self
            .wifi
            .take(wifi, use_, now)
            .map_err(|_| eprintln!("reader-hub: Wi-Fi denied to the sync"))
            .ok()
            .flatten();
        if matches!(wifi.radio(), Radio::Connected(_)) {
            self.tx
                .send(Command::NetUp {
                    may_ask_wifi: wifi.may_switch_on(Use::Automatic),
                })
                .ok();
        }
        action
    }
}

/// Handles a worker notice in the home view; true if the selected library changed.
pub fn on_notice(context: &mut Context, notice: &Notice) -> bool {
    let active = is_active(context);
    let Some(s) = context.reader_hub.as_mut() else {
        return false;
    };
    match notice {
        // `Status` is recorded by `on_app_event`, whatever the view.
        Notice::Status(_)
        | Notice::WantWifi { .. }
        | Notice::Update(_)
        | Notice::Proposed(_)
        | Notice::ManualDone(_)
        | Notice::SleepDone(..)
        | Notice::OpenDone(..) => {}
        Notice::Applied(plan, manifest) => {
            let start = Instant::now();
            // Timed to know whether it holds up the reading.
            let applied = || eprintln!("reader-hub: applied in {} ms", start.elapsed().as_millis());
            s.manifest = Some(manifest.clone());
            let open = s.open.locked().book.clone();
            let open = open.as_deref();
            if active {
                let skipped = plato::apply(&mut context.library, plan, manifest, open);
                context.library.flush();
                s.record_taken(plan, skipped);
                s.applied = plan.number;
                applied();
                s.tell_lost(&context.library);
                return true;
            }
            match Library::new(&s.library_path) {
                Ok(mut library) => {
                    let skipped = plato::apply(&mut library, plan, manifest, open);
                    library.flush();
                    s.record_taken(plan, skipped);
                    s.applied = plan.number;
                    applied();
                    s.tell_lost(&library);
                }
                Err(e) => {
                    eprintln!("reader-hub: can't load the library: {:#}", e);
                    s.record_taken(plan, plan.documents().cloned().collect());
                }
            }
        }
    }
    false
}

/// The status line, shown instead of the library label when the reader-hub library is selected,
/// marked when an update is found and nothing else needs telling.
pub fn status_text(context: &Context) -> Option<String> {
    let s = active(context)?;
    Some(status_label(s.status.as_ref()?, s.offer.as_ref()))
}

/// The version stays in the menu entry: the label is cut after about 21 characters.
fn status_label(line: &StatusLine, offer: Option<&Offer>) -> String {
    match (line, offer) {
        // What is missing takes the time's place: both don't fit.
        (StatusLine::SyncedAt(_, n @ 1..), _) => format!("{n} à télécharger"),
        (StatusLine::SyncedAt(t, _), Some(_)) => format!("màj · Synchro {t}"),
        _ => line.to_string(),
    }
}

/// What to do with a position received for a document.
#[derive(Debug, PartialEq)]
enum Question {
    None,
    Adopt,
    Show,
}

fn next_question(
    pending: Option<(&str, i64)>,
    shown_rev: Option<i64>,
    answered: Option<(&str, i64)>,
    open_id: Option<&str>,
    current_page: usize,
    received_page: impl FnOnce() -> usize,
) -> Question {
    let Some((id, rev)) = pending else {
        return Question::None;
    };
    // A pass started before the answer may announce the same position again.
    let done = answered
        .is_some_and(|(answered_id, answered_rev)| answered_id == id && answered_rev >= rev);
    if open_id != Some(id) || done || shown_rev >= Some(rev) {
        Question::None
    } else if current_page == received_page() {
        Question::Adopt
    } else {
        Question::Show
    }
}

/// How the question names a position: chapter, page numbered as in "Aller à la page", and a whole
/// percentage rounded down (the bottom bar adds a decimal below 1 % and above 99 %).
pub(crate) fn position_label(
    title: &str,
    offset: usize,
    pages_count: usize,
    synthetic: bool,
) -> String {
    let page = if synthetic {
        format!("{:.1}", offset as f64 / BYTES_PER_PAGE)
    } else {
        (offset + 1).to_string()
    };
    let percent = (100.0 * offset as f32 / pages_count as f32).floor();
    let place = format!("page {page} ({percent:.0} %)");
    if title.is_empty() {
        return place;
    }
    // A longer line would be cut at its end, losing the page and the percentage, on a narrow
    // screen.
    let mut short: String = title.chars().take(TITLE_CHARS).collect();
    if short.len() < title.len() {
        short.push('…');
    }
    format!("ch. {short}, {place}")
}

const TITLE_CHARS: usize = 17;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::WHITE;
    use crate::font::Fonts;
    use crate::library::METADATA_FILENAME;
    use crate::metadata::{ReaderInfo, SimpleStatus};
    use crate::reader_hub::domain::types::{Candidate, LocalStatus, NativePlan, Position};
    use crate::view::filler::Filler;
    use crate::wifi::WifiMode;
    use std::sync::mpsc;
    use std::time::Duration;

    fn session(tx: Sender<Command>) -> Session {
        Session {
            tx,
            library_path: PathBuf::new(),
            status: None,
            manifest: None,
            open: worker::Open::default(),
            wifi: Lease::default(),
            offer: None,
            announced: None,
            reader_sync: false,
            pending: None,
            shown: None,
            answered: None,
            last_seq: 0,
            untold: None,
            applied: 0,
            taken: Taken::default(),
        }
    }

    /// A session on `library`, with a manifest: its reading states can be recorded.
    fn synced_session(tx: Sender<Command>, library: &Library) -> Session {
        let mut s = session(tx);
        s.library_path = library.home.clone();
        s.manifest = Some(Reply {
            libraries: Vec::new(),
            groups: Vec::new(),
            documents: Vec::new(),
            tokens: Default::default(),
            saves: Vec::new(),
        });
        s
    }

    #[test]
    fn only_the_books_of_the_reader_hub_library_are_synced() {
        let dir = crate::reader_hub::test_support::TempDir::new("is-synced");
        let mut context = crate::view::intermission::tests::context(&dir);
        let ours = plato::info_from_manifest_document(
            &crate::reader_hub::test_support::manifest().documents[0],
        );
        let mut test_book = ours.clone();
        test_book.file.path = PathBuf::from("test.epub");
        assert!(!is_synced(&context, &ours), "reader-hub is not configured");

        context.reader_hub = Some(synced_session(mpsc::channel().0, &context.library));
        assert!(is_synced(&context, &ours));
        assert!(!is_synced(&context, &test_book));

        context.reader_hub.as_mut().unwrap().library_path = PathBuf::from("/elsewhere");
        assert!(!is_synced(&context, &ours), "another library is selected");
    }

    #[test]
    fn sleeping_with_a_book_open_sends_its_page_in_a_numbered_sync() {
        let dir = crate::reader_hub::test_support::TempDir::new("sleep-sync");
        let library = Library::new(&*dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut s = synced_session(tx, &library);
        s.open.lock().unwrap().book = Some("doc".to_string());
        for (seq, may_ask_wifi) in [(1, true), (2, false)] {
            assert_eq!(s.light_sync(&library, may_ask_wifi), seq);
            assert_eq!(
                rx.try_recv(),
                Ok(Command::Snapshot {
                    docs: Vec::new(),
                    applied: 0
                })
            );
            assert_eq!(rx.try_recv(), Ok(Command::Sleep { seq, may_ask_wifi }));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn sleeping_without_a_book_syncs_too() {
        let dir = crate::reader_hub::test_support::TempDir::new("sleep-no-book");
        let library = Library::new(&*dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut s = synced_session(tx, &library);
        s.light_sync(&library, true);
        assert_eq!(
            rx.try_recv(),
            Ok(Command::Snapshot {
                docs: Vec::new(),
                applied: 0
            })
        );
        assert_eq!(
            rx.try_recv(),
            Ok(Command::Sleep {
                seq: 1,
                may_ask_wifi: true
            })
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn sleeping_with_another_library_reads_reader_hubs() {
        let dir = crate::reader_hub::test_support::TempDir::new("sleep-other-hub");
        let other_dir = crate::reader_hub::test_support::TempDir::new("sleep-other-shown");
        let manifest = crate::reader_hub::test_support::manifest();
        let doc = &manifest.documents[0];
        let mut hubs = Library::new(&*dir).unwrap();
        let info = plato::info_from_manifest_document(doc);
        fs::write(dir.join(&info.file.path), "book").unwrap();
        let reading = ReaderInfo {
            current_page: 900,
            pages_count: 1000,
            ..Default::default()
        };
        hubs.add_document(Info {
            reader: Some(reading),
            ..info
        });
        hubs.flush();
        let other = Library::new(&*other_dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut s = synced_session(tx, &hubs);
        s.manifest = Some(manifest.clone());
        s.light_sync(&other, true);
        let Ok(Command::Snapshot { docs, .. }) = rx.try_recv() else {
            panic!("no snapshot")
        };
        assert_eq!(docs.len(), 1, "{docs:?}");
        assert_eq!(
            (&docs[0].id, docs[0].status, docs[0].offset),
            (&doc.id, LocalStatus::Reading, Some(900))
        );
        assert_eq!(
            rx.try_recv(),
            Ok(Command::Sleep {
                seq: 1,
                may_ask_wifi: true
            })
        );
        // A library that doesn't load: the sync starts all the same.
        fs::remove_file(dir.join(METADATA_FILENAME)).unwrap();
        fs::create_dir(dir.join(METADATA_FILENAME)).unwrap();
        s.light_sync(&other, true);
        assert_eq!(
            rx.try_recv(),
            Ok(Command::Sleep {
                seq: 2,
                may_ask_wifi: true
            })
        );
    }

    /// The list lost too: the reply puts the book back after the sync read the library, and it
    /// can be opened before the next one.
    #[test]
    fn a_book_put_back_with_a_lost_state_is_told_to_the_worker_at_once() {
        let dir = crate::reader_hub::test_support::TempDir::new("put-back-lost");
        let manifest = crate::reader_hub::test_support::manifest();
        let info = plato::info_from_manifest_document(&manifest.documents[0]);
        fs::write(dir.join(&info.file.path), "book").unwrap();
        let mut library = Library::new(&*dir).unwrap();
        library.add_document(Info {
            reader: Some(ReaderInfo::default()),
            ..info
        });
        library.flush();
        let states = dir.join(crate::library::READING_STATES_DIRNAME);
        for entry in fs::read_dir(states).unwrap() {
            fs::write(entry.unwrap().path(), "{").unwrap();
        }
        fs::write(dir.join(METADATA_FILENAME), "{").unwrap();
        let mut context = crate::view::intermission::tests::context(&dir);
        let (tx, rx) = mpsc::channel();
        context.reader_hub = Some(synced_session(tx, &context.library));
        let plan = NativePlan {
            number: 3,
            ..NativePlan::default()
        };
        on_notice(&mut context, &Notice::Applied(plan, manifest.clone()));
        let Ok(Command::Snapshot { docs, applied }) = rx.try_recv() else {
            panic!("no snapshot")
        };
        assert_eq!(applied, 3);
        let told: Vec<_> = docs.iter().map(|d| (d.id.as_str(), d.lost)).collect();
        assert_eq!(told, [(manifest.documents[0].id.as_str(), true)]);
    }

    #[test]
    fn what_the_library_left_out_of_a_plan_is_recorded_for_the_worker() {
        let dir = crate::reader_hub::test_support::TempDir::new("plan-taken");
        let manifest = crate::reader_hub::test_support::manifest();
        let mut context = crate::view::intermission::tests::context(&dir);
        let (tx, _rx) = mpsc::channel();
        let s = synced_session(tx, &context.library);
        s.open.lock().unwrap().book = Some("open".into());
        context.reader_hub = Some(s);
        let plan = NativePlan {
            number: 3,
            apply_status: vec![("open".into(), LocalStatus::Finished)],
            apply_position: vec![("closed".into(), 500, 1000)],
        };
        on_notice(&mut context, &Notice::Applied(plan, manifest));
        let taken = Taken::load(&dir).unwrap();
        assert_eq!(taken.plan, 3);
        assert_eq!(taken.skipped.into_iter().collect::<Vec<_>>(), ["open"]);
    }

    #[test]
    fn rester_ici_on_the_first_page_of_an_unread_book_keeps_it_in_progress() {
        let dir = crate::reader_hub::test_support::TempDir::new("stay-at-start");
        fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/reader_hub/article.epub"
            ),
            dir.join("a.epub"),
        )
        .unwrap();
        let mut context = crate::view::intermission::tests::context(&dir);
        context.library.import(&Default::default());
        // The book's own fonts are found from Plato's directory.
        std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
        context.fonts = Fonts::load().unwrap();
        let (tx, _rx) = mpsc::channel();
        let mut s = synced_session(tx, &context.library);
        s.shown = Some(Proposal {
            candidate: Candidate {
                id: "d".into(),
                position: Position {
                    format: 1,
                    file: "v".into(),
                    spine: 0,
                    fraction: 0.5,
                    approximate: true,
                },
                position_rev: 2,
                write_id: "w".into(),
            },
            offset: 1000,
        });
        context.reader_hub = Some(s);
        let (hub, _events) = mpsc::channel();
        let info = context.library.list(&*dir, None, false).0.remove(0);
        let mut reader = Reader::new(context.fb.rect(), info, &hub, &mut context).unwrap();

        reader.handle_event(
            &Event::Select(EntryId::ReaderHubPosition(Choice::Stay)),
            &hub,
            &mut Default::default(),
            &mut RenderQueue::new(),
            &mut context,
        );

        let info = context.library.book(Path::new("a.epub")).unwrap();
        assert_eq!(info.simple_status(), SimpleStatus::Reading);
    }

    #[test]
    fn waking_with_a_book_open_starts_the_next_light_sync() {
        let dir = crate::reader_hub::test_support::TempDir::new("wake-sync");
        let library = Library::new(&*dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut s = synced_session(tx, &library);
        s.waking(&library, true);
        assert!(rx.try_recv().is_err(), "no book open");
        s.open.lock().unwrap().book = Some("doc".to_string());
        s.light_sync(&library, true);
        assert_eq!(
            rx.try_iter().last(),
            Some(Command::Sleep {
                seq: 1,
                may_ask_wifi: true
            })
        );
        s.waking(&library, false);
        // Its own number: its end must not be taken for that of a later sleep sync.
        assert_eq!(
            rx.try_iter().last(),
            Some(Command::Sleep {
                seq: 2,
                may_ask_wifi: false
            })
        );
        s.library_path = PathBuf::new();
        s.waking(&library, true);
        assert!(rx.try_recv().is_err(), "another library selected");
    }

    #[test]
    fn a_wake_up_tells_only_how_a_sync_that_took_place_ended() {
        let dir = crate::reader_hub::test_support::TempDir::new("wake-result");
        let mut context = crate::view::intermission::tests::context(&dir);
        context.reader_hub = Some(synced_session(mpsc::channel().0, &context.library));
        let mut view = Filler::new(context.fb.rect(), WHITE);
        let (hub, _events) = mpsc::channel();
        let mut rq = RenderQueue::new();
        // What is shown once the sync numbered `seq`, after `between`, ends on `status`.
        let mut end = |context: &mut Context, between: fn(&mut Context), status| {
            context.notices.clear();
            let s = context.reader_hub.as_mut().unwrap();
            s.untold = Some(7);
            between(context);
            let evt = Event::ReaderHub(Notice::SleepDone(7, status));
            on_app_event(&evt, &mut view, &hub, &mut rq, context);
            assert!(!awaits_untold_sync(context));
            context.notices.advance(Instant::now());
            context.notices.message().map(str::to_string)
        };
        let nothing = |_: &mut Context| {};
        let shown = end(&mut context, nothing, StatusLine::Unreachable);
        assert_eq!(shown.as_deref(), Some("Serveur injoignable"));
        let synced = StatusLine::SyncedAt("19 h 26".to_string(), 0);
        let shown = end(&mut context, nothing, synced.clone());
        assert_eq!(shown.as_deref(), Some("Synchronisé à 19 h 26"));
        // The position question tells enough.
        let asking = |context: &mut Context| {
            context.reader_hub.as_mut().unwrap().pending = Some(Proposal {
                candidate: crate::reader_hub::domain::types::Candidate {
                    id: "d".into(),
                    position: serde_json::from_str(
                        r#"{"format":1,"file":"v1","spine":0,"fraction":0.5,"approximate":false}"#,
                    )
                    .unwrap(),
                    position_rev: 1,
                    write_id: "w".into(),
                },
                offset: 0,
            });
        };
        assert_eq!(end(&mut context, asking, synced), None);
        context.reader_hub.as_mut().unwrap().pending = None;
        for status in [StatusLine::Paused(1), StatusLine::WifiOff(1)] {
            assert_eq!(end(&mut context, nothing, status), None);
        }
        // The reader asked for the Wi-Fi meanwhile: the usual messages.
        let asked = |context: &mut Context| {
            want_wifi(context, true, true);
        };
        assert_eq!(end(&mut context, asked, StatusLine::Unreachable), None);
    }

    #[test]
    fn opening_a_book_asks_the_worker_once() {
        let dir = crate::reader_hub::test_support::TempDir::new("open-sync");
        let mut context = crate::view::intermission::tests::context(&dir);
        let (tx, rx) = mpsc::channel();
        context.reader_hub = Some(synced_session(tx, &context.library));
        let info = plato::info_from_manifest_document(
            &crate::reader_hub::test_support::manifest().documents[0],
        );
        let path = info.file.path.clone();
        fs::write(dir.join(&path), "book").unwrap();
        context.library.add_document(info);
        // At startup the book is declared twice.
        assert_eq!(opened(&mut context, &path), None);
        assert_eq!(opened(&mut context, &path), None);
        let sent: Vec<_> = rx.try_iter().collect();
        assert!(
            matches!(sent[..], [Command::Snapshot { .. }, Command::Opened { .. }]),
            "{sent:?}"
        );
        assert!(book_open(&context));
        opened(&mut context, Path::new("test.epub"));
        assert!(rx.try_recv().is_err(), "not a book of reader-hub");
    }

    #[test]
    fn a_book_opening_tells_how_its_sync_ended() {
        let dir = crate::reader_hub::test_support::TempDir::new("open-result");
        let mut context = crate::view::intermission::tests::context(&dir);
        let (tx, rx) = mpsc::channel();
        context.reader_hub = Some(synced_session(tx, &context.library));
        let info = plato::info_from_manifest_document(
            &crate::reader_hub::test_support::manifest().documents[0],
        );
        let path = info.file.path.clone();
        fs::write(dir.join(&path), "book").unwrap();
        context.library.add_document(info);
        let mut view = Filler::new(context.fb.rect(), WHITE);
        let (hub, _events) = mpsc::channel();
        let mut rq = RenderQueue::new();
        // What is shown once the sync of the opening ends on `status`.
        let mut end = |context: &mut Context, failed: bool, status| {
            context.notices.clear();
            reader_closed(context);
            let before = opened(context, &path);
            assert!(awaits_untold_sync(context));
            if failed {
                not_opened(context, before);
            }
            let seq = rx
                .try_iter()
                .filter_map(|c| match c {
                    Command::Opened { seq, .. } => Some(seq),
                    _ => None,
                })
                .last()
                .unwrap();
            let evt = Event::ReaderHub(Notice::OpenDone(seq, status));
            on_app_event(&evt, &mut view, &hub, &mut rq, context);
            assert!(!awaits_untold_sync(context));
            context.notices.advance(Instant::now());
            context.notices.message().map(str::to_string)
        };
        let unreachable = Some(StatusLine::Unreachable);
        let shown = end(&mut context, false, unreachable.clone());
        assert_eq!(shown.as_deref(), Some("Serveur injoignable"));
        for status in [None, Some(StatusLine::Paused(0))] {
            assert_eq!(end(&mut context, false, status), None);
        }
        assert_eq!(end(&mut context, true, unreachable), None);

        // A sync asked from home, still running as the book opens, ends first.
        context.notices.clear();
        reader_closed(&mut context);
        opened(&mut context, &path);
        let seq = context.reader_hub.as_ref().unwrap().last_seq;
        for notice in [
            Notice::ManualDone(StatusLine::Unreachable),
            Notice::OpenDone(seq, Some(StatusLine::Unreachable)),
        ] {
            let evt = Event::ReaderHub(notice);
            on_app_event(&evt, &mut view, &hub, &mut rq, &mut context);
        }
        context.notices.advance(Instant::now());
        assert_eq!(context.notices.message(), Some("Serveur injoignable"));
    }

    #[test]
    fn a_book_opened_on_a_position_of_the_running_sync_has_it_to_show() {
        let dir = crate::reader_hub::test_support::TempDir::new("open-received");
        let mut context = crate::view::intermission::tests::context(&dir);
        context.reader_hub = Some(synced_session(mpsc::channel().0, &context.library));
        let info = plato::info_from_manifest_document(
            &crate::reader_hub::test_support::manifest().documents[0],
        );
        let path = info.file.path.clone();
        fs::write(dir.join(&path), "book").unwrap();
        context.library.add_document(info);
        let proposal = Proposal {
            candidate: crate::reader_hub::domain::types::Candidate {
                id: plato::document_id(&context.library, &path).unwrap(),
                position: serde_json::from_str(
                    r#"{"format":1,"file":"v1","spine":0,"fraction":0.5,"approximate":false}"#,
                )
                .unwrap(),
                position_rev: 4,
                write_id: "other".into(),
            },
            offset: 900,
        };
        let s = context.reader_hub.as_ref().unwrap();
        s.open.lock().unwrap().receive(proposal.clone());
        opened(&mut context, &path);
        assert_eq!(context.reader_hub.unwrap().pending, Some(proposal));
    }

    #[test]
    fn a_book_that_does_not_open_takes_its_received_position_with_it() {
        let dir = crate::reader_hub::test_support::TempDir::new("not-opened");
        let mut context = crate::view::intermission::tests::context(&dir);
        context.reader_hub = Some(synced_session(mpsc::channel().0, &context.library));
        let info = plato::info_from_manifest_document(
            &crate::reader_hub::test_support::manifest().documents[0],
        );
        let path = info.file.path.clone();
        fs::write(dir.join(&path), "book").unwrap();
        context.library.add_document(info);
        let proposal = Proposal {
            candidate: crate::reader_hub::domain::types::Candidate {
                id: plato::document_id(&context.library, &path).unwrap(),
                position: serde_json::from_str(
                    r#"{"format":1,"file":"v1","spine":0,"fraction":0.5,"approximate":false}"#,
                )
                .unwrap(),
                position_rev: 4,
                write_id: "other".into(),
            },
            offset: 900,
        };
        let s = context.reader_hub.as_ref().unwrap();
        s.open.lock().unwrap().receive(proposal);
        let before = opened(&mut context, &path);
        assert!(context.reader_hub.as_ref().unwrap().pending.is_some());
        not_opened(&mut context, before);
        let s = context.reader_hub.unwrap();
        assert_eq!(s.pending, None);
        assert_eq!(s.open.lock().unwrap().book, None);
    }

    #[test]
    fn wifi_asked_on_a_connected_radio_is_up_at_once() {
        let (tx, rx) = mpsc::channel();
        let mut s = session(tx);
        let now = Instant::now();
        let (mut wifi, _) =
            WifiManager::new(WifiMode::OnDemand, Duration::from_secs(180), Radio::On, now);
        assert_eq!(s.want_wifi(&mut wifi, true, true, now), Some(Action::Scan));
        assert!(rx.try_recv().is_err());
        s.want_wifi(&mut wifi, false, true, now);
        wifi.observe(Radio::Connected(None), now);
        assert_eq!(s.want_wifi(&mut wifi, true, false, now), None);
        assert_eq!(rx.try_recv(), Ok(Command::NetUp { may_ask_wifi: true }));
    }

    /// A release published since the last check (2026.12.3 over 2026.12.2) must be found when
    /// the reader asks to update, not only at the next daily check.
    #[test]
    fn selecting_an_update_found_earlier_checks_again() {
        let (tx, rx) = mpsc::channel();
        let mut s = session(tx);
        s.offer = Offer::new("2026.12.2", 1, &"0".repeat(64));
        let dir = crate::reader_hub::test_support::TempDir::new("update-selected");
        let library = Library::new(&*dir).unwrap();
        s.update_selected(&library, true);
        assert_eq!(
            rx.try_recv(),
            Ok(Command::Update {
                install: None,
                may_ask_wifi: true
            })
        );
    }

    #[test]
    fn a_position_reads_as_chapter_page_and_percentage() {
        assert_eq!(
            position_label("Le phare", 111, 360, false),
            "ch. Le phare, page 112 (30 %)"
        );
        assert_eq!(position_label("", 111, 360, false), "page 112 (30 %)");
        let long = "Où l'on retrouve le gardien du phare";
        assert_eq!(
            position_label(long, 0, 360, false),
            "ch. Où l'on retrouve …, page 1 (0 %)"
        );
        assert_eq!(
            position_label("12345678901234567", 0, 360, false),
            "ch. 12345678901234567, page 1 (0 %)"
        );
        // A synthetic page is a number of bytes, shown like "Aller à la page"; the percentage is rounded
        // down.
        assert_eq!(position_label("", 2867, 4096, true), "page 1.4 (69 %)");
    }

    #[test]
    fn a_received_position_is_shown_adopted_or_dropped() {
        let pending = Some(("doc", 5));
        let next = |shown, answered, open, received| {
            next_question(pending, shown, answered, open, 100, || received)
        };
        assert_eq!(next(None, None, Some("doc"), 100), Question::Adopt);
        // The box was dismissed without an answer.
        assert_eq!(next(None, None, Some("doc"), 200), Question::Show);
        assert_eq!(next(Some(4), None, Some("doc"), 200), Question::Show);
        assert_eq!(
            next(None, Some(("doc", 4)), Some("doc"), 200),
            Question::Show
        );
        assert_eq!(
            next(None, Some(("other", 9)), Some("doc"), 200),
            Question::Show
        );
        // Dropped without locating the received page, which lays out its chapter.
        let dropped = |pending, shown, answered, open| {
            next_question(pending, shown, answered, open, 100, || {
                panic!("the received page was located")
            })
        };
        assert_eq!(dropped(None, None, None, Some("doc")), Question::None);
        assert_eq!(dropped(pending, None, None, Some("other")), Question::None);
        assert_eq!(dropped(pending, None, None, None), Question::None);
        assert_eq!(dropped(pending, Some(5), None, Some("doc")), Question::None);
        assert_eq!(
            dropped(pending, None, Some(("doc", 5)), Some("doc")),
            Question::None
        );
        assert_eq!(
            dropped(pending, None, Some(("doc", 6)), Some("doc")),
            Question::None
        );
    }

    /// The bottom bar shows about 21 characters before its ellipsis: the update must come first,
    /// short, and never hide a problem.
    #[test]
    fn update_found_leads_a_healthy_status_line_only() {
        let offer = Offer::new("2099.1.1", 1, &"0".repeat(64)).unwrap();
        let synced = status_label(&StatusLine::SyncedAt("21 h 26".into(), 0), Some(&offer));
        // "Synchronisé à" would push the minutes past the ellipsis.
        assert_eq!(synced, "màj · Synchro 21 h 26");
        assert!(synced.chars().count() <= 21);
        let offline = status_label(&StatusLine::Offline(3), Some(&offer));
        assert_eq!(offline, "Hors ligne · 3 en attente");
    }

    #[test]
    fn missing_files_take_the_time_place_on_the_status_line() {
        let offer = Offer::new("2099.1.1", 1, &"0".repeat(64)).unwrap();
        let synced = StatusLine::SyncedAt("21 h 26".into(), 120);
        for offer in [None, Some(&offer)] {
            let label = status_label(&synced, offer);
            assert!(label.contains("120 à télécharger"), "{label}");
            assert!(label.chars().count() <= 21, "{label}");
        }
    }
}
