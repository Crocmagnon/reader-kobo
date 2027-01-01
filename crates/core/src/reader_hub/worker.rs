//! Runs the sync on its own thread: Plato sends commands, the worker answers with notices.

use super::adapters::epub;
use super::adapters::firmware::HttpFirmware;
use super::adapters::package::{self, Dirs};
use super::adapters::store::{JsonFileStore, Taken, STATE_FILE};
use super::adapters::wire::HttpHub;
use super::domain::adopt::{adopt_applying, answer, candidate, confirm, downloads, hold};
use super::domain::file_name;
use super::domain::ports::{Firmware, Hub, HubError, StateStore};
use super::domain::queue::{ack_saves, mark_sent, record_local, record_save, unmark_sent};
use super::domain::types::{
    Batch, Candidate, Choice, ClientState, LocalDoc, LocalSnapshot, LocalStatus, NativeDoc,
    NativePlan, Position, Reply, SaveRequest, ServerDoc, SyncOutcome, SyncResult, Update,
    UpdateCheck,
};
use super::domain::update::{worth_offering, Offer, UpdateError};
use crate::clock;
use crate::document::epub::EpubDocument;
use crate::document::Document;
use crate::helpers::MutexExt;
use crate::settings::ReaderHubSettings;
use jiff::{Timestamp, ZonedDateTime};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// The worker's delays.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timing {
    /// How long a sync waits for Wi-Fi it asked for.
    pub wifi_wait: Duration,
    /// The download progress is shown at most this often: each change repaints the status line.
    pub progress_every: Duration,
    /// A sync shows its elapsed seconds once it has lasted this long.
    pub show_after: Duration,
    /// The elapsed seconds are refreshed this often.
    pub tick: Duration,
    /// A successful sync checks for an update of reader-kobo at most this often.
    pub update_every: Duration,
    /// A book opened this soon after a successful sync starts none.
    pub fresh: Duration,
    /// How long a failed Wi-Fi wait pauses automatic syncs.
    pub pause: Duration,
    /// The wall clock, which pauses are timed by: `Instant` stops while the device sleeps.
    pub clock: fn() -> SystemTime,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            wifi_wait: Duration::from_secs(45),
            progress_every: Duration::from_secs(2),
            show_after: Duration::from_secs(10),
            tick: Duration::from_secs(2),
            update_every: Duration::from_secs(24 * 3600),
            fresh: Duration::from_secs(60),
            pause: Duration::from_secs(4 * 3600),
            clock: SystemTime::now,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// `manual`: asked by the reader, not by an event. `may_ask_wifi`: the Wi-Fi position lets
    /// automatic syncs turn Wi-Fi on if the server can't be reached for lack of a network (a
    /// manual sync always may); only then does a failed wait pause automatic syncs.
    Sync { manual: bool, may_ask_wifi: bool },
    /// Wi-Fi came up: ends a running Wi-Fi wait, or lifts the pause. `may_ask_wifi` as in `Sync`.
    NetUp { may_ask_wifi: bool },
    /// The Wi-Fi mode changed: lifts the pause. `may_ask_wifi` as in `Sync`, for the new mode.
    ModeChanged { may_ask_wifi: bool },
    /// The device is going to sleep, or woke up with a book open: a light sync (no download, no
    /// update check), always answered by `Notice::SleepDone(seq)`. `may_ask_wifi` as in `Sync`.
    Sleep { seq: u32, may_ask_wifi: bool },
    /// A book was opened: a light sync for its position, unless one succeeded just before.
    /// Answered by `Notice::OpenDone(seq)` while the book stays open. `may_ask_wifi` as in `Sync`.
    Opened { seq: u32, may_ask_wifi: bool },
    /// The time given to the sleep sync ran out, at `at`: ends a Wi-Fi wait, as a failure if
    /// the wait had started by then, without pausing otherwise. A sleep sync still queued won't
    /// wait for Wi-Fi, unless another command asks for a sync after this one. Nothing otherwise.
    Expire { at: Instant },
    /// Plato's current view of the reader-hub documents, `applied` being the number of the last
    /// `NativePlan` it reflects.
    Snapshot { docs: Vec<NativeDoc>, applied: u32 },
    /// Save this link to Readeck at the next sync.
    Save(String),
    /// Asked from the menu: a sync, then a check for an update of reader-kobo (`install`: None),
    /// or the installation of `install`. `may_ask_wifi` as in `Sync`.
    Update {
        install: Option<Offer>,
        may_ask_wifi: bool,
    },
    /// The reader's answer to a `Notice::Proposed`.
    Answer(Proposal, Choice),
    /// A `Notice::Proposed` on the displayed page, adopted without asking.
    Adopt(Proposal),
}

/// A position received for the open document.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub candidate: Candidate,
    /// Native offset of the candidate in the open file.
    pub offset: usize,
}

/// What the UI thread and the worker tell each other in the middle of a pass, when no command
/// or notice can.
#[derive(Debug, Default)]
pub struct Screen {
    /// The ID of the document open on screen, if any: set by the UI thread as it opens and
    /// closes it, read by the worker as late as it can.
    pub book: Option<String>,
    /// Positions the running pass received for documents then closed.
    received: Vec<Proposal>,
    /// Every document open at some point of the running pass, to leave alone until it ends.
    opened: Vec<String>,
    /// A document was opened and the worker has not read its `Opened` yet.
    opening: bool,
    /// The open document's position was sent since it was opened.
    told: bool,
}

impl Screen {
    /// The reader opens `id`: the position the running pass received for it, if any.
    pub(super) fn open(&mut self, id: String) -> Option<Proposal> {
        let proposal = self.received.iter().find(|p| p.candidate.id == id).cloned();
        self.opened.push(id.clone());
        self.opening = true;
        self.told = proposal.is_some();
        self.book = Some(id);
        proposal
    }
}

#[cfg(test)]
impl Screen {
    pub(super) fn receive(&mut self, proposal: Proposal) {
        self.received.push(proposal);
    }
}

pub type Open = Arc<Mutex<Screen>>;

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    Status(StatusLine),
    /// The sync needs the network (`on`) or no longer does. Always in pairs; `manual` is the
    /// sync's trigger.
    WantWifi {
        on: bool,
        manual: bool,
    },
    /// A reply was adopted: Plato applies the plan and refreshes from the manifest.
    Applied(NativePlan, Reply),
    Update(UpdateNotice),
    /// Another device moved the open document: sent before the downloads by a manual, sleep or
    /// wake-up sync, and by any sync the document was opened during or for.
    Proposed(Proposal),
    /// The last status of a manual sync, however it ended: after `Applied`, before the check
    /// for an update.
    ManualDone(StatusLine),
    /// The last notice of the sync that answers `Command::Sleep`, with the latest `seq` merged
    /// into it; at once if no sync is started for it. Carries the status the sleep ends on.
    SleepDone(u32, StatusLine),
    /// How the sync of the opening `seq` ended, if it had one.
    OpenDone(u32, Option<StatusLine>),
}

/// About updates of reader-kobo itself.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateNotice {
    /// The latest release, if worth installing. `manual`: asked from the menu.
    Checked { offer: Option<Offer>, manual: bool },
    /// A check asked from the menu, or an installation, failed.
    Failed(UpdateError),
    /// This version is unpacked, checked and marked ready in `reader-kobo.new/`: Plato restarts
    /// for the supervisor to switch to it. No sync runs until then.
    Installed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum StatusLine {
    /// Seconds since the sync started, once it has lasted a while.
    Syncing(Option<u64>),
    /// Waiting for the Wi-Fi the sync asked for; same seconds as `Syncing`.
    Connecting(Option<u64>),
    /// Files fetched in this pass, failures included, out of `total`.
    Downloading {
        done: usize,
        total: usize,
    },
    /// Local time, like "19 h 26", and the listed documents whose file is still to download.
    SyncedAt(String, usize),
    /// Updates still queued.
    Offline(usize),
    /// Automatic syncs are paused after a failed Wi-Fi wait; updates still queued.
    Paused(usize),
    /// Wi-Fi is off and there is no network; updates still queued.
    WifiOff(usize),
    /// The device went to sleep during the Wi-Fi wait; updates still queued.
    Interrupted(usize),
    Unreachable,
    Unauthorized,
    /// The sync went through but the server refused saving links to Readeck: why.
    SaveRefused(String),
    /// The update's download, in percent.
    UpdateDownloading(u64),
    /// Unpacking and checking the update.
    UpdatePreparing,
    UpdateRestarting,
    UpdateFailed(UpdateError),
}

impl fmt::Display for StatusLine {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            StatusLine::Syncing(None) => write!(f, "Synchronisation…"),
            StatusLine::Syncing(Some(s)) => write!(f, "Synchronisation… {s} s"),
            StatusLine::Connecting(None) => write!(f, "Connexion au Wi-Fi…"),
            StatusLine::Connecting(Some(s)) => write!(f, "Connexion au Wi-Fi… {s} s"),
            StatusLine::Downloading { done, total } => write!(f, "Téléchargement {done}/{total}"),
            StatusLine::SyncedAt(t, 0) => write!(f, "Synchronisé à {t}"),
            StatusLine::SyncedAt(t, n) => write!(f, "Synchronisé à {t}, {n} à télécharger"),
            StatusLine::Offline(n) => write!(f, "Hors ligne · {n} en attente"),
            StatusLine::Paused(n) => write!(f, "En pause · {n} en attente"),
            StatusLine::WifiOff(n) => write!(f, "Wi-Fi éteint · {n} en attente"),
            StatusLine::Interrupted(n) => write!(f, "Interrompue · {n} en attente"),
            StatusLine::Unreachable => write!(f, "Serveur injoignable"),
            StatusLine::Unauthorized => write!(f, "Jeton refusé"),
            StatusLine::SaveRefused(e) => write!(f, "Ajout à Readeck refusé : {e}"),
            StatusLine::UpdateDownloading(p) => write!(f, "Télécharg. màj {p} %"),
            StatusLine::UpdatePreparing => write!(f, "Vérification màj…"),
            StatusLine::UpdateRestarting => write!(f, "Redémarrage màj…"),
            StatusLine::UpdateFailed(e) => write!(f, "Màj : {e}"),
        }
    }
}

/// Starts the worker with the real server and state file. `installed`: the directory of the
/// running reader-kobo, which updates replace.
pub fn spawn(
    settings: ReaderHubSettings,
    installed: PathBuf,
    open: Open,
    notices: impl Fn(Notice) + Send + Sync + 'static,
) -> Sender<Command> {
    let store = JsonFileStore {
        path: settings.library_path.join(STATE_FILE),
    };
    let dir = settings.library_path.clone();
    let (url, token) = (settings.url.clone(), settings.token.clone());
    let hub = move || HttpHub::new(&settings.url, &settings.token);
    let firmware = move || HttpFirmware::new(&url, &token);
    spawn_with(
        hub,
        firmware,
        store,
        dir,
        Dirs::beside(installed),
        open,
        Timing::default(),
        notices,
    )
}

/// `hub` and `firmware` are built on the worker thread.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_with<H: Hub, U: Firmware>(
    hub: impl FnOnce() -> H + Send + 'static,
    firmware: impl FnOnce() -> U + Send + 'static,
    store: impl StateStore + Send + 'static,
    dir: PathBuf,
    dirs: Dirs,
    open: Open,
    timing: Timing,
    notices: impl Fn(Notice) + Send + Sync + 'static,
) -> Sender<Command> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        if let Err(e) = fs::create_dir_all(&dir) {
            eprintln!("reader-hub: can't create {}: {}", dir.display(), e);
        }
        let mut w = Worker {
            state: store.load(),
            hub: hub(),
            updates: Updates {
                firmware: firmware(),
                dirs,
                asked: None,
                restarting: false,
            },
            store,
            positions: Positions {
                dir: dir.clone(),
                memo: HashMap::new(),
            },
            versions: HashMap::new(),
            dir,
            open,
            timing,
            notify: Arc::new(notices),
            ticker: None,
            replied: None,
            last_status: None,
            paused_at: None,
            adopted: 0,
            moved: HashMap::new(),
            recovering: false,
            rx,
        };
        w.recover_plans();
        w.recall_offer();
        w.run();
    });
    tx
}

struct Worker<H, U, S, F> {
    hub: H,
    updates: Updates<U>,
    store: S,
    dir: PathBuf,
    positions: Positions,
    /// The version Plato last reported for each document: the one it opens.
    versions: HashMap<String, String>,
    state: ClientState,
    open: Open,
    timing: Timing,
    notify: Arc<F>,
    /// Shows the elapsed time while a sync runs.
    ticker: Option<Ticker>,
    /// When the reply of the running pass arrived.
    replied: Option<ZonedDateTime>,
    /// The status the last pass ended on.
    last_status: Option<StatusLine>,
    /// When the last Wi-Fi wait failed: for `timing.pause` from then, automatic syncs that may
    /// ask for Wi-Fi send nothing. Never saved, so a restart lifts the pause.
    paused_at: Option<SystemTime>,
    /// Replies adopted since the start: the number of the last `NativePlan`.
    adopted: u32,
    /// The last `NativePlan` that changed each document. In a snapshot older than it, the
    /// document's state is the one it replaces, not a gesture of the reader.
    moved: HashMap<String, u32>,
    /// Plato stopped before recording some plans: whether its library took them is still to
    /// be told.
    recovering: bool,
    rx: Receiver<Command>,
}

/// Updates of reader-kobo, checked and installed after a successful sync.
struct Updates<U> {
    firmware: U,
    dirs: Dirs,
    /// Asked from the menu, for after the next sync.
    asked: Option<UpdateAsk>,
    /// An update is installed and Plato restarts: no sync may write meanwhile.
    restarting: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum UpdateAsk {
    Check,
    Install(Offer),
}

/// What the sync is doing, as the ticker sees it.
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Syncing,
    Connecting,
    /// Shows its own progress: no elapsed time.
    Downloading,
    /// The ticker stops.
    Done,
}

/// Republishes the current phase with the elapsed time every `tick` once `show_after` has
/// passed. Publishes only under the phase lock, and dropping it sets `Phase::Done` and joins
/// the thread: nothing is published after the drop, even when unwinding from a panic.
struct Ticker {
    start: Instant,
    phase: Arc<(Mutex<Phase>, Condvar)>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Ticker {
    fn start(
        start: Instant,
        timing: Timing,
        notify: Arc<impl Fn(Notice) + Send + Sync + 'static>,
    ) -> Ticker {
        let phase = Arc::new((Mutex::new(Phase::Syncing), Condvar::new()));
        let shared = phase.clone();
        let Timing {
            show_after, tick, ..
        } = timing;
        let thread = thread::spawn(move || {
            let (lock, wake) = &*shared;
            let mut next = start + show_after;
            let mut current = lock.locked();
            while *current != Phase::Done {
                let left = next.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    current = wake
                        .wait_timeout(current, left)
                        .expect("lock poisoned by a panic in another thread")
                        .0;
                    continue;
                }
                if let Some(status) = current.status(Some(start.elapsed().as_secs())) {
                    notify(Notice::Status(status));
                }
                next = Instant::now() + tick;
            }
        });
        Ticker {
            start,
            phase,
            thread: Some(thread),
        }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        // Poisoned by a panic while publishing: still stop the thread, don't panic again.
        *self.phase.0.lock().unwrap_or_else(|e| e.into_inner()) = Phase::Done;
        self.phase.1.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Phase {
    fn status(self, elapsed: Option<u64>) -> Option<StatusLine> {
        match self {
            Phase::Syncing => Some(StatusLine::Syncing(elapsed)),
            Phase::Connecting => Some(StatusLine::Connecting(elapsed)),
            Phase::Downloading | Phase::Done => None,
        }
    }
}

impl<H: Hub, U: Firmware, S: StateStore, F: Fn(Notice) + Send + Sync + 'static> Worker<H, U, S, F> {
    /// Commands are read only between passes and during the Wi-Fi wait: those sent while a
    /// batch is in flight wait in the channel, so `record_local` never runs between
    /// taking a batch and the adoption of its reply.
    fn run(&mut self) {
        while let Ok(cmd) = self.rx.recv() {
            let mut next = self.handle(cmd);
            while let Some(ask) = next {
                self.sync(ask);
                // Syncs received meanwhile coalesce into one more pass.
                next = None;
                while let Ok(cmd) = self.rx.try_recv() {
                    match (&mut next, &cmd) {
                        (Some(ask), Command::Expire { .. }) => ask.expired = ask.sleep.is_some(),
                        // The reader woke the device, or a new sleep sync has its own time.
                        (
                            Some(ask),
                            Command::Sync { .. }
                            | Command::Update { .. }
                            | Command::ModeChanged { may_ask_wifi: true }
                            | Command::Sleep { .. }
                            | Command::Opened { .. },
                        ) => ask.expired = false,
                        _ => {}
                    }
                    next = merge(next, self.handle(cmd));
                }
            }
        }
    }

    /// Applies a command; `Some` if it asks for a sync.
    fn handle(&mut self, cmd: Command) -> Option<Ask> {
        if self.updates.restarting
            && matches!(
                cmd,
                Command::Sync { .. }
                    | Command::NetUp { .. }
                    | Command::ModeChanged { .. }
                    | Command::Update { .. }
                    | Command::Opened { .. }
            )
        {
            eprintln!("reader-hub: update: restarting, ignoring {cmd:?}");
            return None;
        }
        match cmd {
            Command::Sync {
                manual: false,
                may_ask_wifi: true,
            } if self.pausing() => {
                (self.notify)(Notice::Status(StatusLine::Paused(self.queued())));
            }
            Command::Sleep { seq, may_ask_wifi }
                if self.updates.restarting || (may_ask_wifi && self.pausing()) =>
            {
                let (why, status) = if self.updates.restarting {
                    ("restarting", StatusLine::UpdateRestarting)
                } else {
                    ("paused", StatusLine::Paused(self.queued()))
                };
                eprintln!("reader-hub: sleep sync not started: {why}");
                (self.notify)(Notice::SleepDone(seq, status));
            }
            Command::Sleep { seq, may_ask_wifi } => {
                self.paused_at = None;
                return Some(Ask {
                    manual: false,
                    may_ask_wifi,
                    sleep: Some(seq),
                    opened: None,
                    light: true,
                    expired: false,
                });
            }
            Command::Opened { seq, may_ask_wifi } => {
                self.open.locked().opening = false;
                let open = self.open()?;
                if self.synced_recently() {
                    let told = self.open.locked().told;
                    if !told {
                        self.propose_known(&open);
                    }
                    (self.notify)(Notice::OpenDone(seq, None));
                } else if may_ask_wifi && self.pausing() {
                    eprintln!("reader-hub: sync not started for the book opened: paused");
                    (self.notify)(Notice::OpenDone(seq, None));
                } else {
                    self.paused_at = None;
                    return Some(Ask {
                        manual: false,
                        may_ask_wifi,
                        sleep: None,
                        opened: Some(seq),
                        light: true,
                        expired: false,
                    });
                }
            }
            // With Wi-Fi off there is no pause: the sync only tries the request.
            Command::Sync {
                manual,
                may_ask_wifi,
            } => {
                self.paused_at = None;
                return Some(Ask::full(manual, may_ask_wifi));
            }
            // Even past its time: the network back is an occasion of its own.
            Command::NetUp { may_ask_wifi } if self.paused_at.is_some() => {
                self.paused_at = None;
                return Some(Ask::full(false, may_ask_wifi));
            }
            Command::NetUp { .. } => {}
            Command::ModeChanged { may_ask_wifi: true } => {
                self.paused_at = None;
                return Some(Ask::full(false, true));
            }
            Command::ModeChanged {
                may_ask_wifi: false,
            } => {
                let n = self.queued();
                if self.paused_at.take().is_some() || n > 0 {
                    (self.notify)(Notice::Status(StatusLine::WifiOff(n)));
                }
            }
            Command::Expire { .. } => {}
            Command::Answer(proposal, choice) => {
                self.answer(proposal, choice, &format!("{choice:?}"))
            }
            Command::Adopt(proposal) => {
                self.answer(proposal, Choice::Go, "on the displayed page, adopted")
            }
            Command::Snapshot { mut docs, applied } => {
                self.read_taken();
                self.settle_recovered(&docs);
                docs.retain(|d| {
                    let behind = self
                        .moved
                        .get(&d.id)
                        .is_some_and(|&number| applied < number);
                    if behind {
                        eprintln!(
                            "reader-hub: {} not recorded: read before the last reply was applied",
                            d.id
                        );
                    }
                    !behind
                });
                // A lost state is not an unread. Forgetting what was adopted makes the next
                // reply a first sight of the document, applied whole. When reader-hub has
                // nothing to give back, only what was recorded here is forgotten: unread, at the
                // start (any other position makes it "reading" there, so an adopted "unread"
                // further on only awaits the book closing), and nothing of it left to send.
                docs.retain(|d| {
                    let unsent = self.state.queue.iter().any(|u| u.document_id == d.id);
                    let known = self.state.docs.get_mut(&d.id).filter(|_| d.lost && !unsent);
                    if let Some(k) = known.filter(|k| {
                        k.adopted.as_ref().is_some_and(|a| {
                            a.status == "unread"
                                && a.position.spine == 0
                                && a.position.fraction == 0.0
                        })
                    }) {
                        k.local = LocalSnapshot {
                            status: LocalStatus::New,
                            position: None,
                        };
                    } else if d.lost && self.state.docs.remove(&d.id).is_some() {
                        eprintln!(
                            "reader-hub: {}: reading state unreadable, taken back from reader-hub",
                            d.id
                        );
                    }
                    !d.lost
                });
                let docs: Vec<LocalDoc> = docs.iter().map(|d| self.local_doc(d)).collect();
                record_local(&mut self.state, &docs);
                self.save();
            }
            Command::Save(url) => {
                record_save(&mut self.state, &url);
                self.save();
            }
            Command::Update {
                install,
                may_ask_wifi,
            } => {
                // An installation asked for wins over a check.
                if install.is_some() || !matches!(self.updates.asked, Some(UpdateAsk::Install(_))) {
                    self.updates.asked = Some(install.map_or(UpdateAsk::Check, UpdateAsk::Install));
                }
                self.paused_at = None;
                return Some(Ask::full(true, may_ask_wifi));
            }
        }
        None
    }

    fn answer(
        &mut self,
        Proposal {
            candidate: c,
            offset,
        }: Proposal,
        choice: Choice,
        how: &str,
    ) {
        let taken = answer(&mut self.state, &c, choice);
        eprintln!(
            "reader-hub: position received for {}: {how} at revision {}{}",
            c.id,
            c.position_rev,
            if taken { "" } else { ", ignored" },
        );
        // The page gone to then reads back as received, not requantized.
        if taken && choice == Choice::Go {
            self.positions
                .memo
                .insert((c.id, c.position.file.clone()), (offset, c.position));
        }
        self.save();
    }

    /// Settles the plans the interface has recorded since. It does so before any `Snapshot`
    /// that counts a plan as applied.
    fn read_taken(&mut self) {
        if self.state.unconfirmed.is_empty() {
            return;
        }
        let Some(taken) = Taken::load(&self.dir) else {
            return;
        };
        let pending = self.state.unconfirmed.len();
        for id in confirm(&mut self.state, taken.plan, &taken.skipped) {
            self.moved.remove(&id);
        }
        if self.state.unconfirmed.len() != pending {
            self.save();
        }
    }

    /// At the start: the plans not recorded before Plato stopped are left for the first
    /// `Snapshot` to settle. The record is then dropped, plan numbers starting over.
    fn recover_plans(&mut self) {
        self.read_taken();
        self.recovering = !self.state.unconfirmed.is_empty();
        Taken::forget(&self.dir);
    }

    /// Settles what `recover_plans` left: a plan whose documents `library` holds as adopted was
    /// applied, the others are planned again.
    fn settle_recovered(&mut self, library: &[NativeDoc]) {
        if !std::mem::take(&mut self.recovering) {
            return;
        }
        let ids: Vec<String> = self.state.unconfirmed.keys().cloned().collect();
        let back: BTreeSet<String> = ids
            .into_iter()
            .filter(|id| !library.iter().any(|d| d.id == *id && self.holds_adopted(d)))
            .collect();
        if !back.is_empty() {
            let list: Vec<&str> = back.iter().map(String::as_str).collect();
            eprintln!(
                "reader-hub: {}: plan not applied, rolled back",
                list.join(", ")
            );
        }
        confirm(&mut self.state, u32::MAX, &back);
        self.save();
    }

    /// Whether the library's `d` has the status adopted for it, and its position if one is known.
    fn holds_adopted(&mut self, d: &NativeDoc) -> bool {
        let Some(local) = self.state.docs.get(&d.id).map(|s| &s.local) else {
            return false;
        };
        if d.status != local.status {
            return false;
        }
        let Some(at) = local
            .position
            .as_ref()
            .filter(|_| d.status != LocalStatus::New)
        else {
            return true;
        };
        // Converted into the listed version, as a plan's positions are.
        let listed = self.state.manifest.as_ref();
        listed
            .and_then(|m| m.documents.iter().find(|s| s.id == d.id))
            .and_then(|s| self.positions.to_native(&d.id, &s.file, at))
            .is_some_and(|(offset, _)| d.offset == Some(offset))
    }

    /// Posts first: Wi-Fi is asked for only if the server can't be reached for lack of a network.
    fn sync(&mut self, mut ask: Ask) {
        let start = Instant::now();
        (self.notify)(Notice::Status(StatusLine::Syncing(None)));
        self.ticker = Some(Ticker::start(start, self.timing, self.notify.clone()));
        let trigger = |ask: Ask| match ask {
            Ask { manual: true, .. } => "manual",
            Ask { sleep: Some(_), .. } => "sleep",
            Ask {
                opened: Some(_), ..
            } => "open",
            _ => "auto",
        };
        eprintln!(
            "reader-hub: {} sync {}",
            clock::now().strftime("%Y-%m-%d %H:%M:%S"),
            trigger(ask)
        );
        // A document open at some point of the pass stays so until its end: the reader records
        // it on close, and the sync that follows settles it. Not reset at the retry after a
        // Wi-Fi wait: a page recorded during the wait is still queued behind it.
        {
            let mut screen = self.open.locked();
            screen.opened = screen.book.iter().cloned().collect();
        }
        let mut asked = false;
        let mut interrupted = false;
        let (result, error) = match self.post(ask) {
            Some(done) => done,
            None if !ask.manual && !ask.may_ask_wifi => {
                self.finish_offline(ask, Some(HubError::NoNetwork))
            }
            None if ask.expired => {
                interrupted = true;
                self.finish_interrupted()
            }
            None => {
                asked = true;
                // Before anything shows the wait: an `Expire` sent from then on is during it.
                let waiting = Instant::now();
                (self.notify)(Notice::WantWifi {
                    on: true,
                    manual: ask.manual,
                });
                self.enter(Phase::Connecting);
                match self.wait_for_wifi(&mut ask, waiting) {
                    WaitEnd::NetUp => {
                        self.enter(Phase::Syncing);
                        match self.post(ask) {
                            Some(done) => done,
                            None => {
                                self.finish(SyncResult::Unreachable, StatusLine::Unreachable);
                                (SyncResult::Unreachable, Some(HubError::NoNetwork))
                            }
                        }
                    }
                    WaitEnd::GaveUp => self.finish_offline(ask, None),
                    WaitEnd::Interrupted => {
                        interrupted = true;
                        self.finish_interrupted()
                    }
                }
            }
        };
        let status = self.last_status.take();
        if let Some(status) = status.clone().filter(|_| ask.manual) {
            (self.notify)(Notice::ManualDone(status));
        }
        // Before giving the network back. A light pass has no update to check, nor any asked for.
        if !ask.light {
            self.after_sync(result, asked);
        }
        if asked {
            (self.notify)(Notice::WantWifi {
                on: false,
                manual: ask.manual,
            });
        }
        eprintln!(
            "reader-hub: {} sync {}: {} after {} s, Wi-Fi {}{}",
            clock::now().strftime("%Y-%m-%d %H:%M:%S"),
            trigger(ask),
            if interrupted {
                "Interrupted".to_string()
            } else {
                format!("{result:?}")
            },
            start.elapsed().as_secs(),
            if asked { "asked" } else { "not asked" },
            error.map(|e| format!(", {e:?}")).unwrap_or_default(),
        );
        if let Some(seq) = ask.opened {
            (self.notify)(Notice::OpenDone(seq, status.clone()));
        }
        if let Some(seq) = ask.sleep {
            // Sent whatever happened: the sleep waits for it.
            let status = status.unwrap_or_else(|| StatusLine::Interrupted(self.queued()));
            (self.notify)(Notice::SleepDone(seq, status));
        }
    }

    /// Checks for an update, or installs it, as asked from the menu; otherwise checks at most
    /// every `timing.update_every`. Only after a successful sync: its network is up, and its
    /// failure says why the update can't be done.
    /// `wifi_held`: the sync holds a use of Wi-Fi until it returns.
    fn after_sync(&mut self, result: SyncResult, wifi_held: bool) {
        let asked = self.updates.asked.take();
        let error = match result {
            SyncResult::Ok => None,
            SyncResult::Offline => Some(UpdateError::NoNetwork),
            SyncResult::Unreachable => Some(UpdateError::Unreachable),
            SyncResult::Unauthorized => Some(UpdateError::Unauthorized),
        };
        if let Some(e) = error {
            if asked.is_some() {
                eprintln!("reader-hub: update: not done, the sync failed ({e:?})");
                (self.notify)(Notice::Update(UpdateNotice::Failed(e)));
            }
            return;
        }
        match asked {
            Some(UpdateAsk::Install(offer)) => {
                // The sync found the network without asking for Wi-Fi: hold it all the same, or
                // the radio goes off on its idle delay in the middle of the download.
                if !wifi_held {
                    (self.notify)(Notice::WantWifi {
                        on: true,
                        manual: true,
                    });
                }
                self.install(&offer);
                if !wifi_held {
                    (self.notify)(Notice::WantWifi {
                        on: false,
                        manual: true,
                    });
                }
            }
            Some(UpdateAsk::Check) => self.check(true),
            None if self.check_due() => self.check(false),
            None => {}
        }
    }

    fn check_due(&self) -> bool {
        let age = self.state.update_check.as_ref().and_then(|c| age(&c.at));
        age.is_none_or(|age| age >= self.timing.update_every)
    }

    /// Announces the update the last check found: the next check may be a day away.
    fn recall_offer(&self) {
        let release = self.state.update_check.as_ref();
        let refused = self.updates.dirs.refused();
        let offer = release
            .and_then(|c| c.release.as_ref())
            .and_then(|(version, size, sha256)| Offer::new(version, *size, sha256))
            .filter(|o| worth_offering(o, super::VERSION, refused.as_deref()));
        if let Some(offer) = offer {
            eprintln!(
                "reader-hub: update: {} found by an earlier check, announced again",
                offer.version()
            );
            (self.notify)(Notice::Update(UpdateNotice::Checked {
                offer: Some(offer),
                manual: false,
            }));
        }
    }

    /// A failed automatic check stays silent and is tried again at the next sync.
    fn check(&mut self, manual: bool) {
        let refused = self.updates.dirs.refused();
        match self.updates.firmware.latest() {
            Ok(latest) => {
                self.state.update_check = Some(UpdateCheck {
                    at: clock::rfc3339(&clock::now()),
                    release: latest
                        .as_ref()
                        .map(|o| (o.version().into(), o.size(), o.sha256().into())),
                });
                self.save();
                let offer = latest
                    .clone()
                    .filter(|o| worth_offering(o, super::VERSION, refused.as_deref()));
                eprintln!(
                    "reader-hub: update: installed {}, latest {}{}",
                    super::VERSION,
                    latest.as_ref().map_or("none", Offer::version),
                    refused
                        .map(|r| format!(", refused {r}"))
                        .unwrap_or_default(),
                );
                (self.notify)(Notice::Update(UpdateNotice::Checked { offer, manual }));
            }
            Err(e) => {
                eprintln!("reader-hub: update: check failed: {e:?}");
                if manual {
                    (self.notify)(Notice::Update(UpdateNotice::Failed(e)));
                }
            }
        }
    }

    fn install(&mut self, offer: &Offer) {
        let start = Instant::now();
        eprintln!(
            "reader-hub: update: installing {} ({} bytes)",
            offer.version(),
            offer.size()
        );
        match self.prepare_update(offer) {
            Ok(carried) => {
                eprintln!(
                    "reader-hub: update: {} ready in {} after {} s, {carried} user files carried; restarting",
                    offer.version(),
                    self.updates.dirs.new.display(),
                    start.elapsed().as_secs(),
                );
                self.updates.restarting = true;
                (self.notify)(Notice::Status(StatusLine::UpdateRestarting));
                (self.notify)(Notice::Update(UpdateNotice::Installed(
                    offer.version().to_string(),
                )));
            }
            Err(e) => {
                eprintln!(
                    "reader-hub: update: {} failed after {} s: {e:?}",
                    offer.version(),
                    start.elapsed().as_secs()
                );
                (self.notify)(Notice::Status(StatusLine::UpdateFailed(e)));
                (self.notify)(Notice::Update(UpdateNotice::Failed(e)));
            }
        }
    }

    /// Downloads, checks and unpacks `offer` into `reader-kobo.new/`, then carries the user's
    /// files over; their count.
    fn prepare_update(&self, offer: &Offer) -> Result<usize, UpdateError> {
        let dirs = &self.updates.dirs;
        let local = |e: std::io::Error| {
            eprintln!("reader-hub: update: {e}");
            UpdateError::Local
        };
        dirs.prepare().map_err(local)?;
        let zip = dirs.package();
        let show = |done: u64| {
            (self.notify)(Notice::Status(StatusLine::UpdateDownloading(
                done * 100 / offer.size(),
            )));
        };
        show(0);
        let mut shown = Instant::now();
        let start = Instant::now();
        let got = self.updates.firmware.download(offer, &zip, &mut |done| {
            if shown.elapsed() >= self.timing.progress_every {
                show(done);
                shown = Instant::now();
            }
        })?;
        if got.size != offer.size() || got.sha256 != offer.sha256() {
            eprintln!(
                "reader-hub: update: downloaded {} bytes, SHA-256 {}; offered {} bytes, {}",
                got.size,
                got.sha256,
                offer.size(),
                offer.sha256()
            );
            let _ = fs::remove_file(&zip);
            return Err(UpdateError::Corrupt);
        }
        eprintln!(
            "reader-hub: update: downloaded {} bytes in {} s",
            got.size,
            start.elapsed().as_secs()
        );
        (self.notify)(Notice::Status(StatusLine::UpdatePreparing));
        let manifest = package::unpack(&zip, &dirs.new).inspect_err(|_| {
            let _ = fs::remove_dir_all(&dirs.update);
            let _ = fs::remove_dir_all(&dirs.new);
        })?;
        fs::remove_dir_all(&dirs.update).map_err(local)?;
        let carried = package::carry_user_files(&dirs.installed, &dirs.new, &manifest)
            .and_then(|carried| {
                dirs.mark_ready(offer.version(), super::VERSION)
                    .map(|()| carried)
            })
            .map_err(|e| {
                let _ = fs::remove_dir_all(&dirs.new);
                local(e)
            })?;
        Ok(carried)
    }

    /// Shows `phase` at once: the Wi-Fi wait without a time, the request again with the
    /// elapsed time if it is already shown.
    fn enter(&self, phase: Phase) {
        let Some(t) = &self.ticker else { return };
        let mut current = t.phase.0.locked();
        *current = phase;
        let elapsed = t.start.elapsed();
        let shown = (phase != Phase::Connecting && elapsed >= self.timing.show_after)
            .then(|| elapsed.as_secs());
        if let Some(status) = phase.status(shown) {
            (self.notify)(Notice::Status(status));
        }
    }

    /// A clock set back since the failed wait ends the pause: it can't be timed any more.
    fn pausing(&self) -> bool {
        self.paused_at.is_some_and(|at| {
            (self.timing.clock)()
                .duration_since(at)
                .is_ok_and(|age| age < self.timing.pause)
        })
    }

    /// Updates and links waiting for the next successful sync.
    fn queued(&self) -> usize {
        self.state.queue.len() + self.state.pending_links.len()
    }

    /// A manual sync shows `Offline`, an automatic one `Paused`, or `WifiOff` if it may not
    /// ask for Wi-Fi. Pauses automatic syncs unless Wi-Fi is off, even after a manual sync.
    fn finish_offline(
        &mut self,
        ask: Ask,
        error: Option<HubError>,
    ) -> (SyncResult, Option<HubError>) {
        let n = self.queued();
        let status = match (ask.manual, ask.may_ask_wifi) {
            (true, _) => StatusLine::Offline(n),
            (false, true) => StatusLine::Paused(n),
            (false, false) => StatusLine::WifiOff(n),
        };
        self.paused_at = ask.may_ask_wifi.then(|| (self.timing.clock)());
        self.finish(SyncResult::Offline, status);
        (SyncResult::Offline, error)
    }

    /// No network and no wait for it: no pause.
    fn finish_interrupted(&mut self) -> (SyncResult, Option<HubError>) {
        // Stored as Offline: older builds can't read a new result in the state file.
        self.finish(SyncResult::Offline, StatusLine::Interrupted(self.queued()));
        (SyncResult::Offline, None)
    }

    /// Waits for `NetUp` since `start`, handling the other commands; a pass has not started yet.
    /// The mode changes and the syncs asked for meanwhile update `ask`.
    fn wait_for_wifi(&mut self, ask: &mut Ask, start: Instant) -> WaitEnd {
        let deadline = start + self.timing.wifi_wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let received = self.rx.recv_timeout(left);
            if matches!(
                received,
                Ok(Command::Sync { .. }
                    | Command::Update { .. }
                    | Command::ModeChanged { may_ask_wifi: true })
            ) {
                ask.light = false;
            }
            match received {
                Ok(Command::NetUp { .. }) => return WaitEnd::NetUp,
                // Older than the wait: it was the request that ran out of time.
                Ok(Command::Expire { at }) if at < start => return WaitEnd::Interrupted,
                Ok(Command::Expire { .. }) => return WaitEnd::GaveUp,
                Ok(Command::Sleep { seq, .. }) => ask.sleep = ask.sleep.max(Some(seq)),
                Ok(Command::Opened { seq, .. }) => {
                    ask.opened = ask.opened.max(Some(seq));
                    self.open.locked().opening = false;
                }
                Ok(Command::ModeChanged { may_ask_wifi }) => {
                    ask.may_ask_wifi = may_ask_wifi;
                    // With Wi-Fi off, automatic syncs don't wait.
                    if !may_ask_wifi && !ask.manual {
                        return WaitEnd::GaveUp;
                    }
                }
                // A manual sync makes the pass manual: Wi-Fi is taken again as an explicit
                // use, which forces a scan.
                Ok(cmd @ Command::Update { .. }) if !ask.manual => {
                    self.handle(cmd);
                    ask.manual = true;
                    (self.notify)(Notice::WantWifi {
                        on: false,
                        manual: false,
                    });
                    (self.notify)(Notice::WantWifi {
                        on: true,
                        manual: true,
                    });
                }
                Ok(Command::Sync { manual: true, .. }) if !ask.manual => {
                    ask.manual = true;
                    (self.notify)(Notice::WantWifi {
                        on: false,
                        manual: false,
                    });
                    (self.notify)(Notice::WantWifi {
                        on: true,
                        manual: true,
                    });
                }
                // This very pass will carry everything queued so far.
                Ok(Command::Sync { .. }) => {}
                Ok(cmd) => {
                    self.handle(cmd);
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    return WaitEnd::GaveUp
                }
            }
        }
    }

    /// `None` for lack of a network, nothing finished; otherwise the finished outcome.
    fn post(&mut self, ask: Ask) -> Option<(SyncResult, Option<HubError>)> {
        // Some syncs come without a `Snapshot`: nothing then tells what the library holds.
        self.read_taken();
        self.settle_recovered(&[]);
        let held = self
            .state
            .manifest
            .as_ref()
            .map(|m| self.held(m))
            .unwrap_or_default();
        // Saved before the request: the device may stop before anything of the reply is.
        let marked = mark_sent(&mut self.state);
        if !marked.is_empty() {
            self.save();
        }
        let batch = Batch {
            updates: self.state.queue.clone(),
            held: held.clone(),
            saves: self
                .state
                .pending_links
                .iter()
                .map(|(url, id)| SaveRequest {
                    id: id.clone(),
                    url: url.clone(),
                })
                .collect(),
        };
        eprintln!("reader-hub: {}", describe(&batch.updates));
        let mut reply = match self.hub.sync(&batch) {
            Ok(r) => r,
            Err(HubError::NoNetwork) => {
                unmark_sent(&mut self.state, &marked);
                if !marked.is_empty() {
                    self.save();
                }
                return None;
            }
            // reader-hub checks the token before reading the body: nothing was applied.
            Err(HubError::Unauthorized) => {
                // `finish` saves.
                unmark_sent(&mut self.state, &marked);
                self.finish(SyncResult::Unauthorized, StatusLine::Unauthorized);
                return Some((SyncResult::Unauthorized, Some(HubError::Unauthorized)));
            }
            Err(e @ (HubError::Unreachable | HubError::Incomplete)) => {
                self.finish(SyncResult::Unreachable, StatusLine::Unreachable);
                return Some((SyncResult::Unreachable, Some(e)));
            }
        };
        self.replied = Some(clock::now());
        let sent: Vec<String> = batch.updates.into_iter().map(|u| u.id).collect();
        let refused = ack_saves(&mut self.state, &std::mem::take(&mut reply.saves));
        let ask_open = ask.manual || ask.sleep.is_some() || ask.opened.is_some();
        self.propose(&sent, &reply, ask_open);
        // A failed download is fetched next time; until then its document is not adopted.
        // The files on disk, not the saved manifest: a lost state file must not refetch them.
        if !ask.light {
            let open = self.opened();
            let open: Vec<&str> = open.iter().map(String::as_str).collect();
            self.download_all(&downloads(&reply, &self.held(&reply), &open));
        }
        let held = self.held(&reply);
        let manifest = reply.clone();
        // Read last: a document opened during the downloads is still deferred.
        let open = self.opened();
        self.open.locked().received.clear();
        let open: Vec<&str> = open.iter().map(String::as_str).collect();
        let missing = downloads(&manifest, &held, &open).len();
        let mut native = HashMap::new();
        let applies = |id: &str, pos: &Position| {
            let offset = manifest
                .documents
                .iter()
                .find(|d| d.id == id)
                .and_then(|d| self.positions.to_native(id, &d.file, pos));
            if let Some(o) = offset {
                native.insert(id.to_string(), o);
            }
            offset.is_some()
        };
        let before = self.state.docs.clone();
        let plan = adopt_applying(&mut self.state, &sent, reply, &held, &open, applies);
        self.adopted += 1;
        let moved = plan
            .apply_status
            .iter()
            .map(|(id, _)| id)
            .chain(plan.apply_position.iter().map(|(id, _)| id));
        self.moved
            .extend(moved.clone().map(|id| (id.clone(), self.adopted)));
        hold(&mut self.state, self.adopted, &before, moved);
        self.save();
        let plan = NativePlan {
            number: self.adopted,
            apply_status: plan.apply_status,
            apply_position: plan
                .apply_position
                .iter()
                .filter_map(|(id, _)| {
                    let (offset, pages) = *native.get(id)?;
                    Some((id.clone(), offset, pages))
                })
                .collect(),
        };
        (self.notify)(Notice::Applied(plan, manifest));
        let status = if refused.is_empty() {
            let at = clock::now().strftime("%-H h %M").to_string();
            StatusLine::SyncedAt(at, missing)
        } else {
            StatusLine::SaveRefused(refused.join(" ; "))
        };
        self.finish(SyncResult::Ok, status);
        Some((SyncResult::Ok, None))
    }

    /// Asks about the position `reply` holds for the open document, if another device moved
    /// it and `ask_open` or it was just opened. Keeps those of the other documents, for one
    /// opened before the pass ends.
    fn propose(&mut self, sent: &[String], reply: &Reply, ask_open: bool) {
        let held = self.held(reply);
        let asks = |screen: &Screen, id: &str| {
            screen.book.as_deref() == Some(id) && (ask_open || screen.opening)
        };
        // The open document first: its question must not wait for the others' files.
        let first = self.open();
        let mut documents: Vec<&str> = reply.documents.iter().map(|d| d.id.as_str()).collect();
        documents.sort_by_key(|&id| first.as_deref() != Some(id));
        for id in documents {
            let log = asks(&self.open.locked(), id);
            let Some(p) = self.proposal(sent, reply, &held, id, log) else {
                continue;
            };
            let mut screen = self.open.locked();
            if asks(&screen, id) {
                screen.told = true;
                drop(screen);
                self.ask(p);
            } else {
                screen.received.push(p);
            }
        }
    }

    /// Asks about the position the last reply left pending for `id`, without a request.
    fn propose_known(&mut self, id: &str) {
        let Some(reply) = self.state.manifest.clone() else {
            return;
        };
        let held = self.held(&reply);
        if let Some(p) = self.proposal(&[], &reply, &held, id, true) {
            self.ask(p);
        }
    }

    fn ask(&self, p: Proposal) {
        let c = &p.candidate;
        let local = self
            .state
            .docs
            .get(&c.id)
            .and_then(|d| d.local.position.as_ref());
        eprintln!(
            "reader-hub: position received for {}: local {local:?}, received {:?} at revision {}",
            c.id, c.position, c.position_rev,
        );
        (self.notify)(Notice::Proposed(p));
    }

    /// What to ask about `id`, if another device moved it. `log`: say why it can't be asked.
    fn proposal(
        &mut self,
        sent: &[String],
        reply: &Reply,
        held: &BTreeMap<String, String>,
        id: &str,
        log: bool,
    ) -> Option<Proposal> {
        let c = candidate(&self.state, sent, reply, held, Some(id))?;
        let not_asked = |why: &str| {
            if log {
                eprintln!(
                    "reader-hub: position received for {} at revision {}, not asked: {why}",
                    c.id, c.position_rev,
                );
            }
        };
        // Its page would be another one in the version of the library: the position stays
        // pending.
        if self
            .versions
            .get(&c.id)
            .is_some_and(|v| *v != c.position.file)
        {
            not_asked("another version is here");
            return None;
        }
        let Some(offset) = self.positions.offset_of(&c.id, &c.position) else {
            not_asked("unreadable");
            return None;
        };
        Some(Proposal {
            candidate: c,
            offset,
        })
    }

    fn synced_recently(&self) -> bool {
        self.state.last_sync.as_ref().is_some_and(|last| {
            last.result == SyncResult::Ok
                && age(&last.at).is_some_and(|age| age <= self.timing.fresh)
        })
    }

    /// Downloads `todo`, showing the progress at start, at the end, and at most every
    /// `timing.progress_every` in between.
    fn download_all(&self, todo: &[&ServerDoc]) {
        if todo.is_empty() {
            return;
        }
        self.enter(Phase::Downloading);
        let total = todo.len();
        let show = |done| (self.notify)(Notice::Status(StatusLine::Downloading { done, total }));
        show(0);
        let mut shown = Instant::now();
        for (i, doc) in todo.iter().enumerate() {
            self.download(doc);
            if i + 1 < total && shown.elapsed() >= self.timing.progress_every {
                show(i + 1);
                shown = Instant::now();
            }
        }
        show(total);
    }

    /// Downloads to a `.part` file, renamed once checked. A failure is logged and leaves nothing:
    /// the next sync fetches it again.
    fn download(&self, doc: &ServerDoc) {
        let name = self.dir.join(file_name(&doc.id, &doc.file));
        let mut part = name.clone().into_os_string();
        part.push(".part");
        let done = self
            .hub
            .fetch(&doc.file, doc.file_size, part.as_ref())
            .and_then(|()| fs::rename(&part, &name).map_err(|e| format!("rename: {e}")));
        if let Err(why) = done {
            eprintln!("reader-hub: {}: download failed: {why}", name.display());
            let _ = fs::remove_file(&part);
        }
    }

    /// The documents of `m` whose file is in the library directory.
    fn held(&self, m: &Reply) -> BTreeMap<String, String> {
        m.documents
            .iter()
            .filter(|d| self.dir.join(file_name(&d.id, &d.file)).exists())
            .map(|d| (d.id.clone(), d.file.clone()))
            .collect()
    }

    /// `d` with a protocol position.
    fn local_doc(&mut self, d: &NativeDoc) -> LocalDoc {
        let known = self
            .state
            .docs
            .get(&d.id)
            .and_then(|s| s.local.position.as_ref());
        let listed = self
            .state
            .manifest
            .as_ref()
            .and_then(|m| m.documents.iter().find(|s| s.id == d.id));
        let old = listed.is_some_and(|s| s.file != d.version);
        let version = if old {
            whole_version(&self.dir, &d.id, &d.version)
        } else {
            d.version.clone()
        };
        let server = listed.map(|s| &s.state.position);
        let position = match (d.status, d.offset) {
            // The library is behind a position already known in the new version: its page is
            // not one the reader turned to.
            (LocalStatus::Reading | LocalStatus::Finished, Some(_))
                if old && known.is_some_and(|k| listed.is_some_and(|s| s.file == k.file)) =>
            {
                known.cloned()
            }
            (LocalStatus::Reading | LocalStatus::Finished, Some(offset)) => self
                .positions
                .to_protocol(&d.id, &version, offset, known, server),
            _ => None,
        };
        self.versions.insert(d.id.clone(), version);
        LocalDoc {
            id: d.id.clone(),
            status: d.status,
            position,
        }
    }

    fn open(&self) -> Option<String> {
        self.open.locked().book.clone()
    }

    fn opened(&self) -> Vec<String> {
        self.open.locked().opened.clone()
    }

    /// Records the outcome (read by tools/e2e) and shows it, the ticker stopped.
    fn finish(&mut self, result: SyncResult, status: StatusLine) {
        // Joins the ticker before the final status.
        self.ticker = None;
        self.state.last_sync = Some(SyncOutcome {
            // A position written during the downloads is not in the reply.
            at: clock::rfc3339(&self.replied.take().unwrap_or_else(clock::now)),
            result,
        });
        self.save();
        self.last_status = Some(status.clone());
        (self.notify)(Notice::Status(status));
    }

    fn save(&self) {
        if let Err(e) = self.store.save(&self.state) {
            eprintln!("reader-hub: can't save the state: {}", e);
        }
    }
}

/// The time since the RFC 3339 date `at`. None if unreadable, or ahead of the clock, which is
/// then wrong or was set back: nothing is recent by it, nor put off.
fn age(at: &str) -> Option<Duration> {
    let at = at.parse::<Timestamp>().ok()?;
    clock::now().timestamp().duration_since(at).try_into().ok()
}

/// A batch in the log: never its links.
fn describe(updates: &[Update]) -> String {
    let positions: String = updates
        .iter()
        .filter_map(|u| {
            let p = u.position.as_ref()?;
            Some(format!(
                ", {} at spine {} fraction {:.4} of {:.12} on revision {}",
                u.document_id, p.spine, p.fraction, p.file, u.base_rev,
            ))
        })
        .collect();
    format!("sending {} updates{positions}", updates.len())
}

/// The version of the file of `id` whose name starts with `start`: the sha256 of its content.
fn whole_version(dir: &Path, id: &str, start: &str) -> String {
    let hash = fs::read(dir.join(file_name(id, start))).map(|bytes| {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    });
    match hash {
        Ok(h) if h.starts_with(start) => h,
        _ => start.to_string(),
    }
}

enum WaitEnd {
    NetUp,
    /// Out of time (the wait's or the sleep sync's), or Wi-Fi switched off for an automatic pass.
    GaveUp,
    Interrupted,
}

/// What a sync was asked for; syncs coalesced into one pass are merged.
#[derive(Clone, Copy)]
struct Ask {
    manual: bool,
    may_ask_wifi: bool,
    /// The latest `Command::Sleep` to answer.
    sleep: Option<u32>,
    /// The latest `Command::Opened` to answer: its position is asked about even by an automatic
    /// pass.
    opened: Option<u32>,
    /// Only sleep syncs and book openings asked: no download, no update check.
    light: bool,
    /// The sleep sync's time ran out while it was queued: without network, no Wi-Fi.
    expired: bool,
}

impl Ask {
    fn full(manual: bool, may_ask_wifi: bool) -> Ask {
        Ask {
            manual,
            may_ask_wifi,
            sleep: None,
            opened: None,
            light: false,
            expired: false,
        }
    }
}

fn merge(a: Option<Ask>, b: Option<Ask>) -> Option<Ask> {
    match (a, b) {
        (Some(a), Some(b)) => Some(Ask {
            manual: a.manual || b.manual,
            may_ask_wifi: a.may_ask_wifi || b.may_ask_wifi,
            sleep: a.sleep.max(b.sleep),
            opened: a.opened.max(b.opened),
            light: a.light && b.light,
            expired: a.expired,
        }),
        (a, b) => a.or(b),
    }
}

/// Converts positions with the documents' files in `dir`.
struct Positions {
    dir: PathBuf,
    /// The positions last converted or applied, by (document ID, file version):
    /// (native offset, protocol position). Spares opening the EPUB while the offset is
    /// unchanged, and reads an applied server position back exactly.
    memo: HashMap<(String, String), (usize, Position)>,
}

impl Positions {
    /// `known`, the last recorded position, and `server`, the manifest's, are reported as is
    /// while Plato is still there, in that order.
    fn to_protocol(
        &mut self,
        id: &str,
        version: &str,
        offset: usize,
        known: Option<&Position>,
        server: Option<&Position>,
    ) -> Option<Position> {
        let key = (id.to_string(), version.to_string());
        if let Some((o, pos)) = self.memo.get(&key) {
            if *o == offset {
                return Some(pos.clone());
            }
        }
        // Byte offsets don't depend on the layout: the default one will do.
        let mut doc = EpubDocument::new(self.dir.join(file_name(id, version))).ok()?;
        let pos = [known, server]
            .into_iter()
            .flatten()
            .find(|p| p.file == version && epub::to_native(&mut doc, p) == Some(offset))
            .cloned()
            .or_else(|| epub::to_protocol(&mut doc, version, offset))?;
        self.memo.insert(key, (offset, pos.clone()));
        Some(pos)
    }

    /// The native offset of `pos`, not memoized: the reader isn't there.
    fn offset_of(&self, id: &str, pos: &Position) -> Option<usize> {
        let mut doc = EpubDocument::new(self.dir.join(file_name(id, &pos.file))).ok()?;
        epub::to_native(&mut doc, pos)
    }

    /// (native offset, pages count) of `pos`. The shelf's progress is offset / pages count,
    /// both in bytes for an EPUB.
    fn to_native(&mut self, id: &str, version: &str, pos: &Position) -> Option<(usize, usize)> {
        let mut doc = EpubDocument::new(self.dir.join(file_name(id, version))).ok()?;
        let offset = epub::to_native(&mut doc, pos)?;
        let key = (id.to_string(), version.to_string());
        self.memo.insert(key, (offset, pos.clone()));
        Some((offset, doc.pages_count()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Library, METADATA_FILENAME, READING_STATES_DIRNAME};
    use crate::metadata::{ReaderInfo, SimpleStatus};
    use crate::reader_hub::adapters::package::tests::{good_files, package};
    use crate::reader_hub::adapters::plato;
    use crate::reader_hub::domain::fixtures::*;
    use crate::reader_hub::domain::ports::{Downloaded, HubError};
    use crate::reader_hub::domain::queue::{record_local, record_save};
    use crate::reader_hub::domain::types::{
        Batch, ClientState, Kind, LocalStatus, SaveResult, ServerState, UpdateCheck,
    };
    use crate::settings::ImportSettings;
    use jiff::SignedDuration;
    use sha2::Digest;
    use std::collections::{BTreeSet, VecDeque};
    use std::fs;
    use std::io;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::{Arc, Mutex};

    use crate::reader_hub::test_support::{manifest as fixture, TempDir, ARTICLE};

    #[derive(Default)]
    struct FakeHub {
        /// Replies in order; the fixture once they run out.
        replies: Mutex<VecDeque<Result<Reply, HubError>>>,
        sent: Mutex<Vec<Batch>>,
        /// Versions whose next download is cut mid-body.
        cut: Mutex<BTreeSet<String>>,
        /// Each sync signals the first sender, then waits on the receiver.
        gate: Option<(Sender<()>, Mutex<Receiver<()>>)>,
        /// Same, for each download.
        fetch_gate: Option<(Sender<()>, Mutex<Receiver<()>>)>,
        /// (batches sent so far, version) of each download.
        fetched: Mutex<Vec<(usize, String)>>,
    }

    fn pass_gate(gate: &Option<(Sender<()>, Mutex<Receiver<()>>)>) {
        if let Some((entered, release)) = gate {
            entered.send(()).unwrap();
            let _ = release.lock().unwrap().recv();
        }
    }

    impl Hub for Arc<FakeHub> {
        fn sync(&self, batch: &Batch) -> Result<Reply, HubError> {
            self.sent.lock().unwrap().push(batch.clone());
            pass_gate(&self.gate);
            self.replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(fixture()))
        }

        fn fetch(&self, version: &str, _: u64, dest: &Path) -> Result<(), String> {
            pass_gate(&self.fetch_gate);
            let pass = self.sent.lock().unwrap().len();
            self.fetched
                .lock()
                .unwrap()
                .push((pass, version.to_string()));
            if self.cut.lock().unwrap().remove(version) {
                fs::write(dest, "half").unwrap();
                return Err("cut".into());
            }
            fs::write(dest, format!("epub {version}")).unwrap();
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeFirmware {
        /// Replies in order; no release once they run out.
        latest: Mutex<VecDeque<Result<Option<Offer>, UpdateError>>>,
        checks: Mutex<usize>,
        /// What a download writes.
        package: Mutex<Vec<u8>>,
    }

    impl Firmware for Arc<FakeFirmware> {
        fn latest(&self) -> Result<Option<Offer>, UpdateError> {
            *self.checks.lock().unwrap() += 1;
            self.latest.lock().unwrap().pop_front().unwrap_or(Ok(None))
        }

        fn download(
            &self,
            _: &Offer,
            dest: &Path,
            progress: &mut dyn FnMut(u64),
        ) -> Result<Downloaded, UpdateError> {
            let bytes = self.package.lock().unwrap().clone();
            fs::write(dest, &bytes).unwrap();
            progress(bytes.len() as u64);
            let sha256 = sha2::Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            Ok(Downloaded {
                size: bytes.len() as u64,
                sha256,
            })
        }
    }

    impl StateStore for Arc<Mutex<ClientState>> {
        fn load(&self) -> ClientState {
            self.lock().unwrap().clone()
        }
        fn save(&self, state: &ClientState) -> io::Result<()> {
            *self.lock().unwrap() = state.clone();
            Ok(())
        }
    }

    struct Rig {
        tx: Sender<Command>,
        notices: Receiver<Notice>,
        hub: Arc<FakeHub>,
        firmware: Arc<FakeFirmware>,
        store: Arc<Mutex<ClientState>>,
        open: Open,
        dir: TempDir,
    }

    fn rig(name: &str, state: ClientState, wait: Duration, hub: FakeHub) -> Rig {
        rig_every(name, state, wait, hub, Timing::default().progress_every)
    }

    /// `every`: the download progress interval.
    fn rig_every(
        name: &str,
        state: ClientState,
        wait: Duration,
        hub: FakeHub,
        every: Duration,
    ) -> Rig {
        let timing = Timing {
            wifi_wait: wait,
            progress_every: every,
            ..Timing::default()
        };
        rig_timing(name, state, hub, timing)
    }

    fn rig_timing(name: &str, state: ClientState, hub: FakeHub, timing: Timing) -> Rig {
        rig_updates(name, state, hub, FakeFirmware::default(), timing)
    }

    fn rig_updates(
        name: &str,
        state: ClientState,
        hub: FakeHub,
        firmware: FakeFirmware,
        timing: Timing,
    ) -> Rig {
        rig_hooked(name, state, hub, firmware, timing, |_, _| {})
    }

    /// `hook` runs on the worker thread as each notice is sent, with the library directory.
    fn rig_hooked(
        name: &str,
        state: ClientState,
        hub: FakeHub,
        firmware: FakeFirmware,
        timing: Timing,
        hook: impl Fn(&Notice, &Path) + Send + Sync + 'static,
    ) -> Rig {
        rig_in(TempDir::new(name), state, hub, firmware, timing, hook)
    }

    /// `rig_hooked` in the library `dir`, which a restart keeps.
    fn rig_in(
        dir: TempDir,
        state: ClientState,
        hub: FakeHub,
        firmware: FakeFirmware,
        timing: Timing,
        hook: impl Fn(&Notice, &Path) + Send + Sync + 'static,
    ) -> Rig {
        let hub = Arc::new(hub);
        let firmware = Arc::new(firmware);
        let store = Arc::new(Mutex::new(state));
        let (ntx, notices) = mpsc::channel();
        let fake = hub.clone();
        let fake_firmware = firmware.clone();
        let open = Open::default();
        let library = dir.to_path_buf();
        let tx = spawn_with(
            move || fake,
            move || fake_firmware,
            store.clone(),
            dir.to_path_buf(),
            Dirs::beside(dir.join("adds/reader-kobo")),
            open.clone(),
            timing,
            move |n| {
                hook(&n, &library);
                let _ = ntx.send(n);
            },
        );
        Rig {
            tx,
            notices,
            hub,
            firmware,
            store,
            open,
            dir,
        }
    }

    impl Rig {
        fn send(&self, c: Command) {
            self.tx.send(c).unwrap();
        }

        /// Stops the worker once it is idle; returns every notice it sent.
        fn finish(self) -> (Vec<Notice>, ClientState, Arc<FakeHub>, TempDir) {
            drop(self.tx);
            let notices = self.notices.iter().collect();
            let state = self.store.lock().unwrap().clone();
            (notices, state, self.hub, self.dir)
        }
    }

    fn statuses(notices: &[Notice]) -> Vec<StatusLine> {
        notices
            .iter()
            .filter_map(|n| match n {
                Notice::Status(StatusLine::SyncedAt(_, missing)) => {
                    Some(StatusLine::SyncedAt(String::new(), *missing))
                }
                Notice::Status(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }

    fn plans(notices: &[Notice]) -> Vec<NativePlan> {
        notices
            .iter()
            .filter_map(|n| match n {
                Notice::Applied(p, _) => Some(p.clone()),
                _ => None,
            })
            .collect()
    }

    /// Doc "d" (file "v1") as Plato reads it.
    /// A snapshot taken before any reply was applied.
    fn snapshot_of(docs: Vec<NativeDoc>) -> Command {
        Command::Snapshot { docs, applied: 0 }
    }

    fn native(status: LocalStatus, offset: Option<usize>) -> Vec<NativeDoc> {
        vec![NativeDoc {
            id: "d".into(),
            version: "v1".into(),
            status,
            offset,
            lost: false,
        }]
    }

    /// The protocol position of `offset` in `ARTICLE`.
    fn article_at(offset: usize) -> Position {
        epub::to_protocol(&mut EpubDocument::new(ARTICLE).unwrap(), "v1", offset).unwrap()
    }

    #[test]
    fn positions_convert_with_the_file() {
        let dir = TempDir::new("positions");
        fs::copy(ARTICLE, dir.join("d1-v1.epub")).unwrap();
        let mut p = Positions {
            dir: dir.to_path_buf(),
            memo: HashMap::new(),
        };
        let at = p.to_protocol("d1", "v1", 900, None, None).unwrap();
        assert_eq!(at, article_at(900));
        assert!(at.fraction > 0.0);

        // Same offset: the EPUB isn't opened again.
        fs::remove_file(dir.join("d1-v1.epub")).unwrap();
        assert_eq!(p.to_protocol("d1", "v1", 900, None, None), Some(at));
        assert_eq!(p.to_protocol("d1", "v1", 901, None, None), None);

        // An applied position reads back exactly, not requantized: nothing to send back.
        fs::copy(ARTICLE, dir.join("d1-v1.epub")).unwrap();
        let server = Position {
            format: 1,
            file: "v1".into(),
            spine: 0,
            fraction: 0.4321,
            approximate: false,
        };
        let (offset, pages) = p.to_native("d1", "v1", &server).unwrap();
        assert_eq!(pages, EpubDocument::new(ARTICLE).unwrap().pages_count());
        assert_eq!(
            p.to_protocol("d1", "v1", offset, None, None),
            Some(server.clone())
        );

        // Nothing memoized (after a restart): Plato still at the server's position reports it.
        let mut fresh = Positions {
            dir: dir.to_path_buf(),
            memo: HashMap::new(),
        };
        assert_eq!(
            fresh.to_protocol("d1", "v1", offset, None, Some(&server)),
            Some(server.clone())
        );
        let other = Position {
            file: "v0".into(),
            ..server
        };
        assert_ne!(
            fresh.to_protocol("d1", "v1", offset + 1, None, Some(&other)),
            Some(other)
        );
    }

    const WIFI_WAIT: Duration = Duration::from_secs(45);
    const AUTO: Command = Command::Sync {
        manual: false,
        may_ask_wifi: true,
    };
    const MANUAL: Command = Command::Sync {
        manual: true,
        may_ask_wifi: true,
    };
    const AUTO_NO_WIFI: Command = Command::Sync {
        manual: false,
        may_ask_wifi: false,
    };
    const MANUAL_WIFI_OFF: Command = Command::Sync {
        manual: true,
        may_ask_wifi: false,
    };
    const NET_UP: Command = Command::NetUp { may_ask_wifi: true };

    /// The hub answers "no network" first.
    fn offline_hub() -> FakeHub {
        offline_hub_n(1)
    }

    fn offline_hub_n(n: usize) -> FakeHub {
        let hub = FakeHub::default();
        for _ in 0..n {
            hub.replies
                .lock()
                .unwrap()
                .push_back(Err(HubError::NoNetwork));
        }
        hub
    }

    fn asked_wifi(notices: &[Notice]) -> bool {
        notices.iter().any(|n| matches!(n, Notice::WantWifi { .. }))
    }

    fn synced() -> StatusLine {
        StatusLine::SyncedAt(String::new(), 0)
    }

    fn downloading(done: usize, total: usize) -> StatusLine {
        StatusLine::Downloading { done, total }
    }

    #[test]
    fn download_progress_is_throttled() {
        let r = rig_every(
            "progress",
            ClientState::default(),
            WIFI_WAIT,
            FakeHub::default(),
            Duration::ZERO,
        );
        r.send(AUTO);
        let (notices, ..) = r.finish();
        assert_eq!(
            statuses(&notices),
            vec![
                StatusLine::Syncing(None),
                downloading(0, 2),
                downloading(1, 2),
                downloading(2, 2),
                synced()
            ]
        );
    }

    #[test]
    fn no_progress_without_downloads() {
        let mut s = ClientState::default();
        s.manifest = Some(fixture());
        let r = rig("no-progress", s, WIFI_WAIT, FakeHub::default());
        for f in ["d1-v1.epub", "d2-v2.epub"] {
            fs::write(r.dir.join(f), "epub").unwrap();
        }
        r.send(AUTO);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap()[0].held.len(), 2);
        assert_eq!(
            statuses(&notices),
            vec![StatusLine::Syncing(None), synced()]
        );
    }

    /// A client holding doc "d" with one finished-reading update queued.
    fn queued() -> ClientState {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.1)));
        s
    }

    #[test]
    fn status_line_is_french() {
        assert_eq!(StatusLine::Syncing(None).to_string(), "Synchronisation…");
        assert_eq!(
            StatusLine::Syncing(Some(14)).to_string(),
            "Synchronisation… 14 s"
        );
        assert_eq!(
            StatusLine::Connecting(None).to_string(),
            "Connexion au Wi-Fi…"
        );
        assert_eq!(
            StatusLine::Connecting(Some(12)).to_string(),
            "Connexion au Wi-Fi… 12 s"
        );
        assert_eq!(
            StatusLine::SyncedAt("19 h 26".into(), 0).to_string(),
            "Synchronisé à 19 h 26"
        );
        assert_eq!(
            StatusLine::SyncedAt("19 h 26".into(), 2).to_string(),
            "Synchronisé à 19 h 26, 2 à télécharger"
        );
        assert_eq!(
            StatusLine::Offline(3).to_string(),
            "Hors ligne · 3 en attente"
        );
        assert_eq!(StatusLine::Paused(3).to_string(), "En pause · 3 en attente");
        assert_eq!(
            StatusLine::WifiOff(3).to_string(),
            "Wi-Fi éteint · 3 en attente"
        );
        assert_eq!(
            StatusLine::Interrupted(3).to_string(),
            "Interrompue · 3 en attente"
        );
        assert_eq!(StatusLine::Unreachable.to_string(), "Serveur injoignable");
        assert_eq!(
            StatusLine::SaveRefused("Lien non pris en charge".into()).to_string(),
            "Ajout à Readeck refusé : Lien non pris en charge"
        );
        assert_eq!(StatusLine::Unauthorized.to_string(), "Jeton refusé");
        assert_eq!(
            StatusLine::Downloading { done: 3, total: 12 }.to_string(),
            "Téléchargement 3/12"
        );
        // The Libra Colour shows 21 characters of the bottom bar's label in full and cuts 24.
        assert_eq!(
            StatusLine::UpdateDownloading(100).to_string(),
            "Télécharg. màj 100 %"
        );
        assert_eq!(StatusLine::UpdatePreparing.to_string(), "Vérification màj…");
        assert_eq!(StatusLine::UpdateRestarting.to_string(), "Redémarrage màj…");
        assert_eq!(file_name("d1", "0123456789abcdef"), "d1-0123456789ab.epub");
        assert_eq!(file_name("d1", "v1"), "d1-v1.epub");
    }

    #[test]
    fn online_sync_never_asks_wifi() {
        let r = rig("posts", reading(), WIFI_WAIT, FakeHub::default());
        r.send(snapshot_of(native(LocalStatus::Finished, None)));
        r.send(AUTO);
        let (notices, state, hub, dir) = r.finish();

        let sent = hub.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].updates.len(), 1);
        assert_eq!(sent[0].updates[0].kind, Kind::MarkRead);
        assert!(sent[0].held.is_empty());
        assert!(state.queue.is_empty());
        assert_eq!(state.manifest, Some(fixture()));

        let plan = notices.iter().find_map(|n| match n {
            Notice::Applied(p, m) => Some((p.clone(), m.clone())),
            _ => None,
        });
        let (_, manifest) = plan.expect("Applied notice");
        assert_eq!(manifest, fixture());
        assert_eq!(
            fs::read_to_string(dir.join("d1-v1.epub")).unwrap(),
            "epub v1"
        );
        assert_eq!(
            fs::read_to_string(dir.join("d2-v2.epub")).unwrap(),
            "epub v2"
        );
        assert_eq!(
            statuses(&notices),
            vec![
                StatusLine::Syncing(None),
                downloading(0, 2),
                downloading(2, 2),
                synced()
            ]
        );
        assert!(!asked_wifi(&notices));
    }

    #[test]
    fn saves_are_sent_until_answered() {
        let mut s = ClientState::default();
        record_save(&mut s, "https://a.example/");
        let first = s.pending_links["https://a.example/"].clone();
        let hub = FakeHub::default();
        let answered = |saves| Ok(Reply { saves, ..fixture() });
        // Not answered (an older server, or a transient Readeck error), then the first is
        // refused; the fixture's reply answers none.
        hub.replies.lock().unwrap().push_back(answered(vec![]));
        hub.replies
            .lock()
            .unwrap()
            .push_back(answered(vec![SaveResult {
                id: first.clone(),
                error: Some("Lien non pris en charge".into()),
            }]));
        let r = rig("saves", s, WIFI_WAIT, hub);
        r.send(Command::Save("https://b.example/".into()));
        // One pass at a time: syncs sent together coalesce.
        let mut ends = vec![];
        for _ in 0..3 {
            r.send(AUTO);
            loop {
                if let Notice::Status(s @ (StatusLine::SyncedAt(..) | StatusLine::SaveRefused(_))) =
                    r.notices.recv().unwrap()
                {
                    ends.push(s);
                    break;
                }
            }
        }
        let (_, state, hub, _dir) = r.finish();

        let sent = hub.sent.lock().unwrap().clone();
        let urls = |b: &Batch| b.saves.iter().map(|q| q.url.clone()).collect::<Vec<_>>();
        assert_eq!(urls(&sent[0]), ["https://a.example/", "https://b.example/"]);
        assert_eq!(sent[1].saves, sent[0].saves);
        assert_eq!(sent[2].saves, sent[0].saves[1..]);
        assert_eq!(
            state.pending_links,
            BTreeMap::from([(
                "https://b.example/".to_string(),
                sent[2].saves[0].id.clone()
            )])
        );
        assert!(
            state.manifest.unwrap().saves.is_empty(),
            "not kept in the stored manifest"
        );
        // A refusal is shown once, in place of the sync time.
        assert!(matches!(ends[0], StatusLine::SyncedAt(..)));
        assert_eq!(
            ends[1],
            StatusLine::SaveRefused("Lien non pris en charge".into())
        );
        assert!(matches!(ends[2], StatusLine::SyncedAt(..)));
    }

    #[test]
    fn offline_count_includes_saves() {
        let mut s = queued();
        record_save(&mut s, "https://a.example/");
        let r = rig("offline-saves", s, Duration::ZERO, offline_hub());
        r.send(AUTO);
        let (notices, ..) = r.finish();
        assert!(statuses(&notices).contains(&StatusLine::Paused(2)));
    }

    #[test]
    fn worker_keeps_queue_on_truncated_body() {
        let hub = FakeHub::default();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::Incomplete));
        let mut before = queued();
        let r = rig("truncated", before.clone(), WIFI_WAIT, hub);
        r.send(AUTO);
        mark_sent(&mut before);
        let (notices, state, _, _dir) = r.finish();
        assert_eq!(state.queue, before.queue);
        assert_eq!(state.docs, before.docs);
        assert_eq!(
            statuses(&notices),
            vec![StatusLine::Syncing(None), StatusLine::Unreachable]
        );
        assert!(!notices.iter().any(|n| matches!(n, Notice::Applied(..))));
    }

    /// What reader-hub ends on after `batches`, by the rules of its `reconcile.go`.
    fn reconcile(mut server: ServerState, batches: &[Batch]) -> ServerState {
        for u in batches.iter().flat_map(|b| &b.updates) {
            let position = u.position.clone().unwrap();
            let current =
                u.base_rev == server.position_rev || u.prev_write_id == server.position_write_id;
            if current || position.fraction > server.position.fraction {
                server.position = position;
                server.position_rev += 1;
                server.position_write_id = u.id.clone();
            }
        }
        server
    }

    /// A step back after a reply lost on the way: reader-hub applied what was sent.
    struct LostReply {
        /// The server's state before the first request.
        server: (f64, i64, &'static str),
        /// Native offsets read before the lost reply, then after it.
        read: (usize, usize),
    }

    const LOST_REPLY: LostReply = LostReply {
        server: (0.1, 3, "w0"),
        read: (2000, 900),
    };

    #[test]
    fn a_step_back_survives_a_lost_reply() {
        let LostReply {
            server: (fraction, rev, write),
            read: (ahead, back),
        } = LOST_REPLY;
        let hub = FakeHub::default();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::Unreachable));
        let (entered, syncing) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let r = rig(
            "lost-reply",
            reading(),
            WIFI_WAIT,
            FakeHub {
                gate: Some((entered, Mutex::new(released))),
                ..hub
            },
        );
        fs::copy(ARTICLE, r.dir.join("d-v1.epub")).unwrap();
        r.send(snapshot_of(native(LocalStatus::Reading, Some(ahead))));
        r.send(AUTO);
        syncing.recv().unwrap();
        release.send(()).unwrap();
        r.send(snapshot_of(native(LocalStatus::Reading, Some(back))));
        r.send(AUTO);
        syncing.recv().unwrap();
        let server = reconcile(
            server_state(1, "reading", fraction, rev, write),
            &r.hub.sent.lock().unwrap(),
        );
        assert_eq!(server.position, article_at(back));
        r.hub
            .replies
            .lock()
            .unwrap()
            .push_back(Ok(manifest(vec![doc("d", server)])));
        release.send(()).unwrap();
        let (notices, state, _, _dir) = r.finish();
        assert!(state.queue.is_empty(), "{:?}", state.queue);
        assert_eq!(state.docs["d"].local.position, Some(article_at(back)));
        assert!(plans(&notices).iter().all(|p| p.apply_position.is_empty()));
    }

    /// The device stops while the reply's files download: nothing of the reply is saved.
    #[test]
    fn a_position_in_flight_is_not_replaced_after_a_stop_during_the_downloads() {
        let hub = FakeHub::default();
        hub.replies.lock().unwrap().push_back(Ok(manifest(vec![doc(
            "e",
            server_state(1, "unread", 0.0, 0, ""),
        )])));
        let (entered, fetching) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let mut before = reading();
        record_local(&mut before, &local(LocalStatus::Reading, Some(0.6)));
        let r = rig(
            "stop-downloading",
            before,
            WIFI_WAIT,
            FakeHub {
                fetch_gate: Some((entered, Mutex::new(released))),
                ..hub
            },
        );
        r.send(AUTO);
        fetching.recv().unwrap();
        let mut stopped = r.store.lock().unwrap().clone();
        release.send(()).unwrap();
        r.finish();
        record_local(&mut stopped, &local(LocalStatus::Reading, Some(0.4)));
        assert_eq!(stopped.queue.len(), 2);
        assert_eq!(stopped.queue[1].prev_write_id, stopped.queue[0].id);
    }

    /// Without a connection nothing left the device: the next position replaces the waiting one.
    #[test]
    fn a_position_that_never_left_is_replaced() {
        let mut before = reading();
        before.docs.get_mut("d").unwrap().last_write_id = "w0".into();
        record_local(&mut before, &local(LocalStatus::Reading, Some(0.6)));
        let r = rig("never-left", before, WIFI_WAIT, offline_hub());
        r.send(AUTO_NO_WIFI);
        let (_, mut state, _, _dir) = r.finish();
        record_local(&mut state, &local(LocalStatus::Reading, Some(0.4)));
        assert_eq!(state.queue.len(), 1);
        assert_eq!(state.queue[0].prev_write_id, "w0");
    }

    #[test]
    fn an_offline_sync_keeps_the_mark_of_a_lost_reply() {
        let hub = FakeHub::default();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::Unreachable));
        let mut before = reading();
        record_local(&mut before, &local(LocalStatus::Reading, Some(0.6)));
        let r = rig("lost-then-offline", before, WIFI_WAIT, hub);
        r.send(AUTO);
        let (_, mut state, _, _dir) = r.finish();
        let lost = state.queue[0].id.clone();

        record_local(&mut state, &local(LocalStatus::Reading, Some(0.4)));
        let r = rig("offline-after-lost", state, WIFI_WAIT, offline_hub());
        r.send(AUTO_NO_WIFI);
        let (_, mut state, _, _dir) = r.finish();

        record_local(&mut state, &local(LocalStatus::Reading, Some(0.2)));
        assert_eq!(state.queue.len(), 2);
        assert!(state.queue[0].sent);
        assert_eq!(state.queue[0].id, lost);
        assert_eq!(state.queue[1].prev_write_id, lost);
    }

    #[test]
    fn worker_reports_unauthorized_on_401() {
        let hub = FakeHub::default();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::Unauthorized));
        let before = queued();
        let r = rig("unauthorized", before.clone(), WIFI_WAIT, hub);
        r.send(AUTO);
        let (notices, state, _, _dir) = r.finish();
        assert_eq!(state.queue, before.queue);
        assert_eq!(
            statuses(&notices),
            vec![StatusLine::Syncing(None), StatusLine::Unauthorized]
        );
    }

    #[test]
    fn worker_gives_up_without_network() {
        let r = rig(
            "offline",
            queued(),
            Duration::from_millis(20),
            offline_hub(),
        );
        // Ignored: no wait is running.
        r.send(NET_UP);
        r.send(AUTO);
        // The sender stays alive: only the bounded wait can end the pass.
        let mut notices = vec![];
        while notices.last()
            != Some(&Notice::WantWifi {
                on: false,
                manual: false,
            })
        {
            let n = r.notices.recv_timeout(Duration::from_secs(5));
            notices.push(n.expect("the Wi-Fi wait is bounded"));
        }
        assert_eq!(
            notices,
            vec![
                Notice::Status(StatusLine::Syncing(None)),
                Notice::WantWifi {
                    on: true,
                    manual: false
                },
                Notice::Status(StatusLine::Connecting(None)),
                Notice::Status(StatusLine::Paused(1)),
                Notice::WantWifi {
                    on: false,
                    manual: false
                },
            ]
        );
        let (rest, state, hub, _dir) = r.finish();
        assert!(rest.is_empty());
        assert_eq!(hub.sent.lock().unwrap().len(), 1);
        assert_eq!(state.queue.len(), 1);
    }

    #[test]
    fn no_network_asks_wifi_then_syncs_on_netup() {
        let r = rig("netup", queued(), WIFI_WAIT, offline_hub());
        r.send(AUTO);
        r.send(NET_UP);
        let (notices, state, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert_eq!(
            notices[1],
            Notice::WantWifi {
                on: true,
                manual: false
            }
        );
        assert_eq!(
            notices.last(),
            Some(&Notice::WantWifi {
                on: false,
                manual: false
            })
        );
        assert_eq!(
            statuses(&notices),
            vec![
                StatusLine::Syncing(None),
                StatusLine::Connecting(None),
                StatusLine::Syncing(None),
                downloading(0, 2),
                downloading(2, 2),
                synced()
            ]
        );
        assert!(state.queue.is_empty());
    }

    #[test]
    fn no_network_without_right_to_ask_ends_at_once() {
        let r = rig("no-right", queued(), WIFI_WAIT, offline_hub());
        r.send(AUTO_NO_WIFI);
        let (notices, ..) = r.finish();
        assert!(!asked_wifi(&notices));
        assert_eq!(
            statuses(&notices),
            vec![StatusLine::Syncing(None), StatusLine::WifiOff(1)]
        );
    }

    /// Waits until `status` is published.
    fn wait_for(r: &Rig, status: StatusLine) {
        loop {
            let n = r
                .notices
                .recv_timeout(Duration::from_secs(5))
                .expect("a status");
            if statuses(&[n]) == [status.clone()] {
                return;
            }
        }
    }

    fn sent(r: &Rig) -> usize {
        r.hub.sent.lock().unwrap().len()
    }

    /// A rig whose first auto sync ended paused.
    fn paused(name: &str) -> Rig {
        let r = rig(name, queued(), Duration::from_millis(20), offline_hub());
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(1));
        r
    }

    #[test]
    fn offline_pauses_auto_syncs() {
        let r = paused("pause");
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(1));
        assert_eq!(sent(&r), 1);
        r.send(NET_UP);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert_eq!(statuses(&notices).last(), Some(&synced()));
    }

    #[test]
    fn wifi_off_never_pauses() {
        let r = rig("wifi-off", queued(), WIFI_WAIT, offline_hub_n(2));
        r.send(AUTO_NO_WIFI);
        wait_for(&r, StatusLine::WifiOff(1));
        r.send(AUTO_NO_WIFI);
        wait_for(&r, StatusLine::WifiOff(1));
        // A radio still connected is used.
        r.send(AUTO_NO_WIFI);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 3);
        assert_eq!(statuses(&notices).last(), Some(&synced()));
        assert!(!asked_wifi(&notices));
    }

    #[test]
    fn mode_change_to_off_ends_the_wait() {
        // The wait would outlast the test's patience: only the mode change ends it.
        let r = rig("mode-in-wait", queued(), WIFI_WAIT, offline_hub_n(2));
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        r.send(Command::ModeChanged {
            may_ask_wifi: false,
        });
        r.send(AUTO_NO_WIFI);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert_eq!(
            notices,
            vec![
                Notice::Status(StatusLine::WifiOff(1)),
                Notice::WantWifi {
                    on: false,
                    manual: false
                },
                Notice::Status(StatusLine::Syncing(None)),
                Notice::Status(StatusLine::WifiOff(1)),
            ]
        );
    }

    const HOUR: u64 = 3600;

    /// A rig paused at noon of a clock of its own, moved by storing seconds in `$now`.
    macro_rules! paused_on_clock {
        ($name:expr, $now:ident) => {{
            static $now: AtomicU64 = AtomicU64::new(12 * HOUR);
            let timing = Timing {
                wifi_wait: Duration::from_millis(20),
                clock: || SystemTime::UNIX_EPOCH + Duration::from_secs($now.load(Ordering::SeqCst)),
                ..Timing::default()
            };
            let r = rig_timing($name, queued(), offline_hub_n(2), timing);
            r.send(AUTO);
            wait_for(&r, StatusLine::Paused(1));
            (r, &$now)
        }};
    }

    #[test]
    fn pause_ends_after_four_hours_and_a_failed_retry_renews_it() {
        let (r, now) = paused_on_clock!("pause-expires", NOW);
        now.store(16 * HOUR - 1, Ordering::SeqCst);
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(1));
        assert_eq!(sent(&r), 1);
        now.store(16 * HOUR, Ordering::SeqCst);
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        wait_for(&r, StatusLine::Paused(1));
        assert_eq!(sent(&r), 2);
        now.store(20 * HOUR - 1, Ordering::SeqCst);
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(1));
        assert_eq!(sent(&r), 2);
        now.store(20 * HOUR, Ordering::SeqCst);
        r.send(AUTO);
        wait_for(&r, synced());
        assert_eq!(sent(&r), 3);
    }

    #[test]
    fn sleep_after_a_long_suspend_retries() {
        let (r, now) = paused_on_clock!("pause-long-sleep", NOW);
        now.store(72 * HOUR, Ordering::SeqCst);
        r.send(Command::Sleep {
            seq: 1,
            may_ask_wifi: true,
        });
        wait_for(&r, StatusLine::Connecting(None));
        wait_for(&r, StatusLine::Paused(1));
        assert_eq!(sent(&r), 2);
    }

    #[test]
    fn book_opened_after_the_pause_retries() {
        let (r, now) = paused_on_clock!("pause-opened", NOW);
        now.store(16 * HOUR, Ordering::SeqCst);
        reader_opens_d(&r);
        let (_, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
    }

    #[test]
    fn network_back_after_four_hours_syncs_at_once() {
        let (r, now) = paused_on_clock!("pause-net-up-late", NOW);
        now.store(17 * HOUR, Ordering::SeqCst);
        r.send(NET_UP);
        wait_for(&r, StatusLine::Connecting(None));
        assert_eq!(sent(&r), 2);
    }

    #[test]
    fn book_opened_after_the_pause_ends_it_for_good() {
        let (r, now) = paused_on_clock!("pause-opened-ends", NOW);
        now.store(16 * HOUR, Ordering::SeqCst);
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        wait_for(&r, StatusLine::Paused(1));
        now.store(20 * HOUR, Ordering::SeqCst);
        reader_opens_d(&r);
        // A sync for an opened book downloads neither of the two documents.
        wait_for(&r, StatusLine::SyncedAt(String::new(), 2));
        assert_eq!(sent(&r), 3);
        // Nothing is left to catch up on.
        r.send(NET_UP);
        let (_, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 3);
    }

    #[test]
    fn clock_set_back_ends_the_pause() {
        let (r, now) = paused_on_clock!("pause-clock-back", NOW);
        now.store(HOUR, Ordering::SeqCst);
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        wait_for(&r, StatusLine::Paused(1));
        assert_eq!(sent(&r), 2);
    }

    #[test]
    fn manual_sync_lifts_pause() {
        let r = paused("manual-lifts");
        r.send(MANUAL);
        wait_for(&r, synced());
        assert_eq!(sent(&r), 2);
    }

    #[test]
    fn manual_offline_shows_offline_and_pauses() {
        let r = rig(
            "manual-offline",
            queued(),
            Duration::from_millis(20),
            offline_hub_n(2),
        );
        r.send(MANUAL);
        wait_for(&r, StatusLine::Offline(1));
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(1));
        assert_eq!(sent(&r), 1);
        // With Wi-Fi off, an automatic sync only tries the request.
        r.send(AUTO_NO_WIFI);
        wait_for(&r, StatusLine::WifiOff(1));
        assert_eq!(sent(&r), 2);
    }

    #[test]
    fn manual_offline_with_wifi_off_does_not_pause() {
        let r = rig(
            "manual-offline-off",
            queued(),
            Duration::from_millis(20),
            offline_hub_n(2),
        );
        r.send(MANUAL_WIFI_OFF);
        wait_for(&r, StatusLine::Offline(1));
        // No pause to lift: a radio connected meanwhile starts no sync.
        r.send(Command::NetUp {
            may_ask_wifi: false,
        });
        r.send(AUTO_NO_WIFI);
        wait_for(&r, StatusLine::WifiOff(1));
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert!(notices.is_empty());
    }

    #[test]
    fn net_up_lifting_a_pause_follows_the_position() {
        let r = rig(
            "netup-off",
            queued(),
            Duration::from_millis(20),
            offline_hub_n(2),
        );
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(1));
        // The radio got connected, then the position went to Off before the worker saw it.
        r.send(Command::NetUp {
            may_ask_wifi: false,
        });
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        // The first pass's end, then a pass that doesn't ask for Wi-Fi.
        assert_eq!(
            notices,
            vec![
                Notice::WantWifi {
                    on: false,
                    manual: false
                },
                Notice::Status(StatusLine::Syncing(None)),
                Notice::Status(StatusLine::WifiOff(1)),
            ]
        );
    }

    #[test]
    fn mode_change_lifts_pause() {
        let r = paused("mode");
        r.send(Command::ModeChanged {
            may_ask_wifi: false,
        });
        wait_for(&r, StatusLine::WifiOff(1));
        assert_eq!(sent(&r), 1);
        r.send(Command::ModeChanged { may_ask_wifi: true });
        wait_for(&r, synced());
        assert_eq!(sent(&r), 2);
    }

    #[test]
    fn mode_change_to_off_replaces_the_pause() {
        let r = rig(
            "mode-empty",
            ClientState::default(),
            Duration::from_millis(20),
            offline_hub(),
        );
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(0));
        // Nothing queued: still no « En pause », so the menu reads « Synchroniser ».
        r.send(Command::ModeChanged {
            may_ask_wifi: false,
        });
        let (notices, ..) = r.finish();
        assert_eq!(statuses(&notices).last(), Some(&StatusLine::WifiOff(0)));
    }

    #[test]
    fn mode_change_to_off_keeps_a_sync_time() {
        let r = rig(
            "mode-synced",
            ClientState::default(),
            WIFI_WAIT,
            FakeHub::default(),
        );
        r.send(AUTO);
        r.send(Command::ModeChanged {
            may_ask_wifi: false,
        });
        let (notices, ..) = r.finish();
        assert_eq!(statuses(&notices).last(), Some(&synced()));
    }

    #[test]
    fn unreachable_does_not_pause() {
        let hub = FakeHub::default();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::Unreachable));
        let r = rig("unreachable-pause", queued(), WIFI_WAIT, hub);
        r.send(AUTO);
        r.send(AUTO);
        let (_, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
    }

    #[test]
    fn held_changes_are_still_recorded() {
        let r = paused("held-save");
        r.send(Command::Save("https://a.example/".into()));
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(2));
    }

    #[test]
    fn server_error_does_not_ask_wifi() {
        let hub = FakeHub::default();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::Unreachable));
        let r = rig("server-error", queued(), WIFI_WAIT, hub);
        r.send(AUTO);
        let (notices, ..) = r.finish();
        assert!(!asked_wifi(&notices));
        assert_eq!(
            statuses(&notices),
            vec![StatusLine::Syncing(None), StatusLine::Unreachable]
        );
    }

    #[test]
    fn wifi_notices_carry_the_trigger() {
        let r = rig("trigger", queued(), WIFI_WAIT, offline_hub());
        r.send(MANUAL);
        r.send(NET_UP);
        let (notices, ..) = r.finish();
        assert_eq!(
            notices[1],
            Notice::WantWifi {
                on: true,
                manual: true
            }
        );
        assert_eq!(
            notices.last(),
            Some(&Notice::WantWifi {
                on: false,
                manual: true
            })
        );
    }

    #[test]
    fn manual_sync_during_auto_wait_makes_the_pass_manual() {
        let r = rig("upgrade", queued(), WIFI_WAIT, offline_hub());
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        r.send(MANUAL);
        // Ends the wait: the pass gives up as a manual one.
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 1);
        assert_eq!(
            notices,
            vec![
                Notice::WantWifi {
                    on: false,
                    manual: false
                },
                Notice::WantWifi {
                    on: true,
                    manual: true
                },
                Notice::Status(StatusLine::Offline(1)),
                Notice::ManualDone(StatusLine::Offline(1)),
                Notice::WantWifi {
                    on: false,
                    manual: true
                },
            ]
        );
    }

    #[test]
    fn second_no_network_is_unreachable() {
        let r = rig("second", queued(), WIFI_WAIT, offline_hub_n(2));
        r.send(AUTO);
        r.send(NET_UP);
        let (notices, ..) = r.finish();
        assert_eq!(
            statuses(&notices),
            vec![
                StatusLine::Syncing(None),
                StatusLine::Connecting(None),
                StatusLine::Syncing(None),
                StatusLine::Unreachable
            ]
        );
        assert_eq!(
            notices.last(),
            Some(&Notice::WantWifi {
                on: false,
                manual: false
            })
        );
    }

    #[test]
    fn interrupted_download_is_refetched() {
        let hub = FakeHub::default();
        hub.cut.lock().unwrap().insert("v2".into());
        let r = rig("refetch", ClientState::default(), WIFI_WAIT, hub);
        r.send(AUTO);
        r.send(AUTO);
        let (notices, _, hub, dir) = r.finish();

        let ends: Vec<_> = statuses(&notices)
            .into_iter()
            .filter(|s| matches!(s, StatusLine::SyncedAt(..)))
            .collect();
        assert_eq!(ends, [StatusLine::SyncedAt(String::new(), 1), synced()]);
        let fetched = hub.fetched.lock().unwrap().clone();
        assert_eq!(
            fetched,
            [(1, "v1".into()), (1, "v2".into()), (2, "v2".into())]
        );
        let sent = hub.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].held.is_empty());
        assert_eq!(sent[1].held, [("d1".to_string(), "v1".to_string())].into());
        // d2, being read elsewhere, gets its state once its file is in.
        let plans = plans(&notices);
        assert!(plans[0].apply_status.iter().all(|(id, _)| id != "d2"));
        assert!(plans[0].apply_position.iter().all(|(id, ..)| id != "d2"));
        assert_eq!(
            plans[1].apply_status,
            vec![("d2".into(), LocalStatus::Reading)]
        );
        assert_eq!(
            fs::read_to_string(dir.join("d2-v2.epub")).unwrap(),
            "epub v2"
        );
        let names: BTreeSet<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(
            names,
            ["d1-v1.epub".to_string(), "d2-v2.epub".to_string()].into()
        );
    }

    #[test]
    fn interrupted_download_leaves_no_file() {
        let hub = FakeHub::default();
        hub.cut.lock().unwrap().insert("v2".into());
        let r = rig("cut", ClientState::default(), WIFI_WAIT, hub);
        r.send(AUTO);
        let (notices, _, _, dir) = r.finish();
        assert!(dir.join("d1-v1.epub").exists());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no .part, no d2");
        // The progress counts attempts; the end of the sync says what is still missing.
        assert_eq!(
            statuses(&notices),
            vec![
                StatusLine::Syncing(None),
                downloading(0, 2),
                downloading(2, 2),
                StatusLine::SyncedAt(String::new(), 1)
            ]
        );
    }

    fn gate() -> ((Sender<()>, Mutex<Receiver<()>>), Receiver<()>, Sender<()>) {
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        ((entered_tx, Mutex::new(release_rx)), entered, release)
    }

    fn gated() -> (FakeHub, Receiver<()>, Sender<()>) {
        let (gate, entered, release) = gate();
        let hub = FakeHub {
            gate: Some(gate),
            ..FakeHub::default()
        };
        (hub, entered, release)
    }

    #[test]
    fn syncs_coalesce() {
        let (hub, entered, release) = gated();
        let r = rig(
            "coalesce",
            ClientState::default(),
            Duration::from_millis(20),
            hub,
        );
        r.send(AUTO);
        entered.recv().unwrap();
        // Coalesced into one more pass.
        for c in [AUTO, MANUAL, AUTO] {
            r.send(c);
        }
        release.send(()).unwrap();
        entered.recv().unwrap();
        drop(release);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert!(!asked_wifi(&notices));
    }

    #[test]
    fn snapshot_during_sync_is_applied_after() {
        let (hub, entered, release) = gated();
        let mut s = reading();
        s.docs.get_mut("d").unwrap().last_write_id = "w0".into();
        // Holds d's file: not downloaded again.
        s.manifest = Some(manifest(vec![doc(
            "d",
            server_state(1, "reading", 0.1, 3, "w0"),
        )]));
        let r = rig("snapshot", s, WIFI_WAIT, hub);
        fs::copy(ARTICLE, r.dir.join("d-v1.epub")).unwrap();
        r.send(snapshot_of(native(LocalStatus::Reading, Some(900))));
        r.send(AUTO);
        entered.recv().unwrap();
        let in_flight = r.hub.sent.lock().unwrap()[0].updates[0].id.clone();
        let reply = manifest(vec![doc(
            "d",
            server_state(1, "reading", 0.4, 4, &in_flight),
        )]);
        r.hub.replies.lock().unwrap().push_back(Ok(reply));
        r.send(snapshot_of(native(LocalStatus::Reading, Some(1500))));
        release.send(()).unwrap();
        drop(release);
        let (_, state, hub, _dir) = r.finish();

        let sent = hub.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].updates.len(), 1);
        assert_eq!(sent[0].updates[0].position, Some(article_at(900)));
        // Recorded after the reply: a new update on top of the adopted write.
        assert_eq!(state.queue.len(), 1);
        let u = &state.queue[0];
        assert_eq!(u.position, Some(article_at(1500)));
        assert_eq!(
            (u.base_rev, u.prev_write_id.as_str()),
            (4, in_flight.as_str())
        );
    }

    #[test]
    fn document_opened_during_sync_is_deferred() {
        let (hub, entered, release) = gated();
        let r = rig("opened", ClientState::default(), WIFI_WAIT, hub);
        r.send(AUTO);
        entered.recv().unwrap();
        let _ = r.open.lock().unwrap().open("d2".into());
        release.send(()).unwrap();
        drop(release);
        let (notices, state, _, dir) = r.finish();
        assert!(!dir.join("d2-v2.epub").exists());
        let plan = &plans(&notices)[0];
        assert!(plan.apply_status.iter().all(|(id, _)| id != "d2"));
        assert!(plan.apply_position.iter().all(|(id, ..)| id != "d2"));
        assert_eq!(state.docs.get("d2").and_then(|d| d.adopted.as_ref()), None);
    }

    /// The native offset of `position` in `ARTICLE`.
    fn offset_of(position: &Position) -> usize {
        epub::to_native(&mut EpubDocument::new(ARTICLE).unwrap(), position).unwrap()
    }

    /// Doc "d" adopted at revision 3, its page last recorded at `local`.
    fn read_at(local: Position) -> ClientState {
        let mut s = reading();
        let d = s.docs.get_mut("d").unwrap();
        d.last_write_id = "w0".into();
        d.adopted.as_mut().unwrap().position = local.clone();
        d.local.position = Some(local);
        s
    }

    /// Another device moved "d" to `received` (revision 4), and "e" is new, so to download.
    fn moved_elsewhere(received: Position) -> Reply {
        let mut moved = server_state(1, "reading", 0.0, 4, "other");
        moved.position = received;
        manifest(vec![
            doc("d", moved),
            doc("e", server_state(1, "unread", 0.0, 0, "")),
        ])
    }

    /// A rig holding "d" (`ARTICLE`), whose hub answers each `replies` in turn.
    fn rig_holding_d(name: &str, state: ClientState, hub: FakeHub, replies: &[Reply]) -> Rig {
        hub.replies
            .lock()
            .unwrap()
            .extend(replies.iter().cloned().map(Ok));
        let r = rig(name, state, WIFI_WAIT, hub);
        fs::copy(ARTICLE, r.dir.join("d-v1.epub")).unwrap();
        r
    }

    fn open_d(r: &Rig) {
        r.open.lock().unwrap().book = Some("d".into());
    }

    fn close(r: &Rig) {
        r.open.lock().unwrap().book.take();
    }

    fn page(offset: usize) -> Command {
        snapshot_of(native(LocalStatus::Reading, Some(offset)))
    }

    /// Collects notices up to the proposal.
    fn wait_proposal(r: &Rig, seen: &mut Vec<Notice>) -> Proposal {
        loop {
            let n = r
                .notices
                .recv_timeout(Duration::from_secs(5))
                .expect("a proposal");
            seen.push(n.clone());
            if let Notice::Proposed(p) = n {
                return p;
            }
        }
    }

    fn proposed(notices: &[Notice]) -> bool {
        notices.iter().any(|n| matches!(n, Notice::Proposed(_)))
    }

    #[test]
    fn manual_sync_proposes_before_downloading() {
        let received = pos(0.5);
        let r = rig_holding_d(
            "propose",
            reading(),
            FakeHub::default(),
            &[moved_elsewhere(received.clone())],
        );
        open_d(&r);
        r.send(MANUAL);
        let (notices, ..) = r.finish();
        let at = notices
            .iter()
            .position(|n| matches!(n, Notice::Proposed(_)))
            .expect("a proposal");
        let download = notices
            .iter()
            .position(|n| matches!(n, Notice::Status(StatusLine::Downloading { .. })))
            .unwrap();
        assert!(at < download, "{notices:?}");
        assert_eq!(
            notices[at],
            Notice::Proposed(Proposal {
                offset: offset_of(&received),
                candidate: Candidate {
                    id: "d".into(),
                    position: received,
                    position_rev: 4,
                    write_id: "other".into(),
                },
            })
        );
    }

    #[test]
    fn auto_sync_never_proposes() {
        let r = rig_holding_d(
            "propose-auto",
            reading(),
            FakeHub::default(),
            &[moved_elsewhere(pos(0.5))],
        );
        open_d(&r);
        r.send(AUTO);
        let (notices, ..) = r.finish();
        assert!(!proposed(&notices), "{notices:?}");
    }

    #[test]
    fn unreadable_position_is_not_proposed() {
        let received = Position {
            format: 2,
            ..pos(0.5)
        };
        let r = rig_holding_d(
            "propose-format",
            reading(),
            FakeHub::default(),
            &[moved_elsewhere(received)],
        );
        open_d(&r);
        r.send(MANUAL);
        let (notices, state, ..) = r.finish();
        assert!(!proposed(&notices), "{notices:?}");
        assert_eq!(state.last_sync.map(|o| o.result), Some(SyncResult::Ok));
    }

    #[test]
    fn proposing_does_not_move_the_current_page() {
        let local = Position {
            fraction: 0.4321,
            approximate: false,
            ..pos(0.0)
        };
        let offset = offset_of(&local);
        let r = rig_holding_d(
            "propose-still",
            read_at(local),
            FakeHub::default(),
            &[moved_elsewhere(pos(0.7))],
        );
        open_d(&r);
        r.send(MANUAL);
        wait_proposal(&r, &mut vec![]);
        r.send(page(offset));
        let (_, state, ..) = r.finish();
        assert!(state.queue.is_empty(), "{:?}", state.queue);
    }

    #[test]
    fn unmoved_page_stays_unmoved_after_a_restart() {
        // From a device that isn't a Kobo: not the fraction this page converts to.
        let local = pos(0.47);
        let offset = offset_of(&local);
        let r = rig_holding_d(
            "restart-before",
            read_at(local),
            FakeHub::default(),
            &[moved_elsewhere(pos(0.2))],
        );
        open_d(&r);
        r.send(MANUAL);
        wait_proposal(&r, &mut vec![]);
        let (_, state, ..) = r.finish();
        let r = rig_holding_d("restart-after", state, FakeHub::default(), &[]);
        r.send(page(offset));
        let (_, state, ..) = r.finish();
        assert!(state.queue.is_empty(), "{:?}", state.queue);
    }

    /// A chapter past the end of `ARTICLE`, further than any page of it.
    fn past_the_end() -> Position {
        Position {
            spine: 9,
            ..pos(0.5)
        }
    }

    /// The page as read once every reply was applied.
    fn applied_page(offset: usize) -> Command {
        Command::Snapshot {
            docs: native(LocalStatus::Reading, Some(offset)),
            applied: u32::MAX,
        }
    }

    #[test]
    fn unappliable_position_does_not_move_the_base() {
        let local = pos(0.1);
        let reply = moved_elsewhere(past_the_end());
        let r = rig_holding_d(
            "unappliable",
            read_at(local.clone()),
            FakeHub::default(),
            &[reply.clone(), reply.clone(), reply],
        );
        let mut notices = vec![];
        r.send(AUTO);
        wait_synced(&r, &mut notices);
        r.send(applied_page(offset_of(&local)));
        r.send(AUTO);
        wait_synced(&r, &mut notices);
        let next = article_at(offset_of(&pos(0.3)));
        r.send(applied_page(offset_of(&next)));
        r.send(AUTO);
        let (last, state, hub, _dir) = r.finish();
        notices.extend(last);

        assert!(plans(&notices)
            .iter()
            .all(|p| p.apply_position.iter().all(|(id, ..)| id != "d")));
        let sent = hub.sent.lock().unwrap().clone();
        assert!(sent[1].updates.is_empty(), "{:?}", sent[1].updates);
        assert_eq!(sent[2].updates.len(), 1);
        assert_eq!(sent[2].updates[0].position, Some(next));
        assert_eq!(sent[2].updates[0].base_rev, 3);
        assert_eq!(state.docs["d"].adopted.as_ref().unwrap().position_rev, 3);
    }

    #[test]
    fn unappliable_position_of_a_new_document_leaves_base_zero() {
        let reply = moved_elsewhere(past_the_end());
        let r = rig_holding_d(
            "unappliable-new",
            ClientState::default(),
            FakeHub::default(),
            &[reply.clone(), reply],
        );
        r.send(AUTO);
        r.send(applied_page(offset_of(&pos(0.3))));
        r.send(AUTO);
        let (_, _, hub, _dir) = r.finish();

        let sent = hub.sent.lock().unwrap().clone();
        assert_eq!(sent[1].updates.len(), 1);
        assert_eq!(sent[1].updates[0].base_rev, 0);
    }

    #[test]
    fn book_closed_during_the_request_stays_deferred() {
        let (hub, entered, release) = gated();
        let local = pos(0.1);
        let received = pos(0.5);
        let reply = moved_elsewhere(received.clone());
        let r = rig_holding_d(
            "close-request",
            read_at(local.clone()),
            hub,
            &[reply.clone(), reply],
        );
        open_d(&r);
        r.send(AUTO);
        entered.recv().unwrap();
        close(&r);
        r.send(page(offset_of(&local)));
        r.send(AUTO);
        release.send(()).unwrap();
        drop(release);
        let (notices, state, hub, _dir) = r.finish();

        let plans = plans(&notices);
        assert_eq!(plans.len(), 2);
        assert!(
            plans[0].apply_position.iter().all(|(id, ..)| id != "d"),
            "{:?}",
            plans[0]
        );
        assert!(
            plans[0].apply_status.iter().all(|(id, _)| id != "d"),
            "{:?}",
            plans[0]
        );
        assert!(hub.sent.lock().unwrap()[1].updates.is_empty());
        assert!(plans[1]
            .apply_position
            .iter()
            .any(|(id, offset, _)| id == "d" && *offset == offset_of(&received)));
        assert_eq!(state.docs["d"].adopted.as_ref().unwrap().position_rev, 4);
    }

    #[test]
    fn book_closed_during_downloads_stays_deferred() {
        let (request, requested, release_request) = gate();
        let (fetch, fetching, release_fetch) = gate();
        let hub = FakeHub {
            gate: Some(request),
            fetch_gate: Some(fetch),
            ..FakeHub::default()
        };
        let r = rig_holding_d(
            "close-download",
            reading(),
            hub,
            &[moved_elsewhere(pos(0.5))],
        );
        r.send(AUTO);
        requested.recv().unwrap();
        // Opened once the batch is sent, after the pass noted the open book.
        let _ = r.open.lock().unwrap().open("d".into());
        release_request.send(()).unwrap();
        fetching.recv().unwrap();
        close(&r);
        release_fetch.send(()).unwrap();
        drop((release_request, release_fetch));
        let (notices, state, ..) = r.finish();

        let plan = &plans(&notices)[0];
        assert!(
            plan.apply_position.iter().all(|(id, ..)| id != "d"),
            "{plan:?}"
        );
        assert!(
            plan.apply_status.iter().all(|(id, _)| id != "d"),
            "{plan:?}"
        );
        assert_eq!(state.docs["d"].adopted.as_ref().unwrap().position_rev, 3);
    }

    #[test]
    fn book_closed_during_the_request_keeps_the_page_read_over_a_new_version() {
        let (hub, entered, release) = gated();
        let mut newer = moved_elsewhere(Position {
            file: "v2".into(),
            ..pos(0.2)
        });
        newer.documents.truncate(1);
        newer.documents[0].file = "v2".into();
        hub.replies
            .lock()
            .unwrap()
            .extend([Ok(newer.clone()), Ok(newer)]);
        // What `plato::apply` does with a closed book once its new version is on disk.
        let replace = |n: &Notice, library: &Path| {
            if matches!(n, Notice::Applied(..)) && library.join("d-v2.epub").exists() {
                let _ = fs::remove_file(library.join("d-v1.epub"));
            }
        };
        let r = rig_hooked(
            "close-new-version",
            read_at(pos(0.3)),
            hub,
            FakeFirmware::default(),
            Timing::default(),
            replace,
        );
        fs::copy(ARTICLE, r.dir.join("d-v1.epub")).unwrap();
        open_d(&r);
        r.send(AUTO);
        entered.recv().unwrap();
        let turned = offset_of(&pos(0.6));
        r.send(page(turned));
        close(&r);
        r.send(AUTO);
        release.send(()).unwrap();
        drop(release);
        let (_, _, hub, _dir) = r.finish();

        let sent = hub.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        let positions: Vec<_> = sent[1].updates.iter().map(|u| u.position.clone()).collect();
        assert_eq!(positions, [Some(article_at(turned))]);
        // Not fetched while the book counts as open, then by the pass that follows.
        assert_eq!(*hub.fetched.lock().unwrap(), [(2, "v2".to_string())]);
    }

    /// The version of `ARTICLE`, as reader-hub names it: the sha256 of the file.
    fn article_version() -> String {
        sha2::Sha256::digest(fs::read(ARTICLE).unwrap())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// The protocol position of `offset` in `ARTICLE`, as version `version`.
    fn position_in(version: &str, offset: usize) -> Position {
        Position {
            file: version.into(),
            ..article_at(offset)
        }
    }

    /// Doc "d" as reader-hub lists it in version `file`, its position `position`.
    fn listed(file: &str, rev: i64, write: &str, position: Position) -> Reply {
        let mut state = server_state(1, "reading", 0.0, rev, write);
        state.position = position;
        let mut d = doc("d", state);
        d.file = file.into();
        manifest(vec![d])
    }

    /// Plato beside a rig: its library in the rig's directory, holding "d" in the version of
    /// `ARTICLE` read at 10 %, and the manifest its session knows.
    struct Plato {
        lib: Library,
        manifest: Reply,
        applied: u32,
        taken: Taken,
        v1: String,
    }

    impl Plato {
        /// The rig adopted that page at revision 3.
        fn rig(name: &str, hub: FakeHub) -> (Rig, Plato) {
            Plato::rig_with(name, hub, |_| {})
        }

        /// `rig`, the worker's state first put through `change`.
        fn rig_with(name: &str, hub: FakeHub, change: fn(&mut ClientState)) -> (Rig, Plato) {
            let v1 = article_version();
            let read = position_in(&v1, offset_of(&pos(0.1)));
            let known = listed(&v1, 3, "w0", read.clone());
            let mut state = read_at(read);
            state.manifest = Some(known.clone());
            change(&mut state);
            let r = rig(name, state, WIFI_WAIT, hub);
            fs::copy(ARTICLE, r.dir.join(file_name("d", &v1))).unwrap();
            let lib = Library::new(&r.dir).unwrap();
            let mut p = Plato {
                lib,
                manifest: known.clone(),
                applied: 0,
                taken: Taken::default(),
                v1,
            };
            p.apply(&NativePlan::default(), known, false);
            p.read(&pos(0.1));
            (r, p)
        }

        fn apply(&mut self, plan: &NativePlan, manifest: Reply, open: bool) {
            let skipped = plato::apply(&mut self.lib, plan, &manifest, open.then_some("d"));
            self.lib.flush();
            if !(plan.apply_status.is_empty() && plan.apply_position.is_empty()) {
                let home = self.lib.home.clone();
                self.taken
                    .record(&home, plan.number, plan.documents(), skipped);
            }
            self.manifest = manifest;
            self.applied = plan.number;
        }

        /// The path of the version of "d" the library holds.
        fn path(&self) -> PathBuf {
            let paths: Vec<_> = self.lib.db.values().map(|i| i.file.path.clone()).collect();
            assert_eq!(paths.len(), 1, "{paths:?}");
            paths[0].clone()
        }

        fn reader(&self) -> Option<ReaderInfo> {
            self.lib.db.values().next().unwrap().reader.clone()
        }

        fn set_reader(&mut self, reader: ReaderInfo) {
            let path = self.path();
            self.lib.sync_reader_info(path, &reader);
        }

        fn read(&mut self, at: &Position) {
            self.set_reader(ReaderInfo {
                current_page: offset_of(at),
                ..ReaderInfo::default()
            });
        }

        fn snapshot(&self) -> Command {
            Command::Snapshot {
                docs: plato::local_docs(&self.lib, &self.manifest),
                applied: self.applied,
            }
        }

        /// A pass with the book closed, up to the reply: the plan is not applied yet.
        fn receive(&mut self, r: &Rig, reply: Reply) -> (NativePlan, Reply) {
            close(r);
            r.hub.replies.lock().unwrap().push_back(Ok(reply));
            r.send(self.snapshot());
            r.send(MANUAL);
            loop {
                let n = r.notices.recv_timeout(Duration::from_secs(5));
                if let Notice::Applied(plan, manifest) = n.expect("a reply applied") {
                    return (plan, manifest);
                }
            }
        }

        /// The book opened while the reply is on the way: the interface reads the library, then
        /// gets the plan with the book open.
        fn open_before_applying(&mut self, r: &Rig, plan: &NativePlan, manifest: Reply) {
            open_d(r);
            r.send(self.snapshot());
            self.apply(plan, manifest, true);
        }

        /// A pass answered by `reply`, the library applying it; returns the batch sent.
        fn sync(&mut self, r: &Rig, reply: Reply, open: bool) -> Batch {
            if open {
                open_d(r);
            } else {
                close(r);
            }
            r.hub.replies.lock().unwrap().push_back(Ok(reply));
            r.send(self.snapshot());
            r.send(MANUAL);
            loop {
                match r
                    .notices
                    .recv_timeout(Duration::from_secs(5))
                    .expect("a reply applied")
                {
                    // The ticker would keep the wait alive forever.
                    Notice::Status(StatusLine::Unreachable) => panic!("unreachable"),
                    Notice::Proposed(p) => panic!("proposed: {p:?}"),
                    Notice::Applied(plan, manifest) => {
                        self.apply(&plan, manifest, open);
                        return r.hub.sent.lock().unwrap().last().unwrap().clone();
                    }
                    _ => {}
                }
            }
        }
    }

    fn positions(batch: &Batch) -> Vec<Option<Position>> {
        batch.updates.iter().map(|u| u.position.clone()).collect()
    }

    /// `p`'s manifest, "d" moved to 70 % by another device with `status`.
    fn moved_with(p: &Plato, status: &str) -> Reply {
        let mut reply = listed(&p.v1, 4, "other", position_in(&p.v1, offset_of(&pos(0.7))));
        reply.documents[0].state.status = status.into();
        reply
    }

    #[test]
    fn a_position_received_while_its_book_opened_is_applied_by_the_next_sync() {
        for (status, finished) in [("reading", false), ("read", true)] {
            let (r, mut p) = Plato::rig(&format!("opened-late-{status}"), FakeHub::default());
            let reply = moved_with(&p, status);
            let (plan, manifest) = p.receive(&r, reply.clone());
            p.open_before_applying(&r, &plan, manifest);

            let sent = p.sync(&r, reply, false);
            assert!(sent.updates.is_empty(), "{status}: {:?}", sent.updates);
            let reader = p.reader().unwrap();
            assert_eq!(reader.current_page, offset_of(&pos(0.7)), "{status}");
            assert_eq!(reader.finished, finished, "{status}");
        }
    }

    #[test]
    fn a_page_turned_before_the_received_position_was_applied_is_sent_on_the_old_base() {
        for status in ["reading", "read"] {
            let (r, mut p) =
                Plato::rig(&format!("opened-late-turned-{status}"), FakeHub::default());
            let reply = moved_with(&p, status);
            let (plan, manifest) = p.receive(&r, reply.clone());
            p.open_before_applying(&r, &plan, manifest);
            p.read(&pos(0.2));

            let sent = p.sync(&r, reply, false);
            // The server, not this page, decides which position stays.
            assert_eq!(
                positions(&sent),
                [Some(position_in(&p.v1, offset_of(&pos(0.2))))],
                "{status}"
            );
            assert_eq!(sent.updates[0].kind, Kind::SetPosition, "{status}");
            assert_eq!(sent.updates[0].base_rev, 3, "{status}");
        }
    }

    #[test]
    fn plato_stopping_before_its_book_took_the_plan_does_not_lose_the_received_position() {
        let (r, mut p) = Plato::rig("opened-late-stop", FakeHub::default());
        let reply = moved_with(&p, "read");
        p.receive(&r, reply.clone());

        // Restarted, the library never given the plan.
        let again = restarted(r, &mut p);
        let sent = p.sync(&again, reply, false);
        assert!(sent.updates.is_empty(), "{:?}", sent.updates);
        assert!(p.reader().unwrap().finished);
    }

    /// The worker of a Plato stopped, then restarted on the same library and state file.
    fn restarted(r: Rig, p: &mut Plato) -> Rig {
        let (_, state, _, dir) = r.finish();
        p.applied = 0;
        p.taken = Taken::default();
        rig_in(
            dir,
            state,
            FakeHub::default(),
            FakeFirmware::default(),
            Timing::default(),
            |_, _| {},
        )
    }

    #[test]
    fn a_document_first_received_then_read_after_a_stop_keeps_its_page() {
        let (r, mut p) = Plato::rig_with("first-then-stop", FakeHub::default(), |s| s.docs.clear());
        p.set_reader(ReaderInfo::default());
        p.lib.set_status(p.path(), SimpleStatus::New);
        let mut reply = listed(&p.v1, 0, "", position_in(&p.v1, 0));
        reply.documents[0].state.status = "unread".into();
        let (plan, manifest) = p.receive(&r, reply.clone());
        // Applied, and Plato stops before the worker reads it.
        p.apply(&plan, manifest, false);

        let again = restarted(r, &mut p);
        again.send(p.snapshot());
        p.read(&pos(0.5));
        let sent = p.sync(&again, reply, false);
        assert_eq!(
            positions(&sent),
            [Some(position_in(&p.v1, offset_of(&pos(0.5))))]
        );
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.5)));
    }

    #[test]
    fn a_new_cycle_applied_before_a_stop_is_not_answered_with_the_old_page() {
        let (r, mut p) = Plato::rig("applied-then-stop", FakeHub::default());
        p.set_reader(ReaderInfo {
            current_page: offset_of(&pos(0.9)),
            finished: true,
            ..ReaderInfo::default()
        });
        let mut known = p.manifest.clone();
        known.documents[0].state.status = "read".into();
        p.sync(&r, known, false);
        // Read again elsewhere, up to a position this copy cannot convert.
        let mut reply = listed(&p.v1, 9, "other", position_in(&p.v1, offset_of(&pos(0.3))));
        reply.documents[0].state.cycle = 2;
        reply.documents[0].state.position.format = 2;
        let (plan, manifest) = p.receive(&r, reply.clone());
        p.apply(&plan, manifest, false);

        let again = restarted(r, &mut p);
        let sent = p.sync(&again, reply, false);
        assert!(sent.updates.is_empty(), "{:?}", sent.updates);
    }

    /// Whether the plan was applied or skipped, pages turned before the stop don't tell.
    #[test]
    fn pages_turned_before_a_stop_are_sent_on_the_base_of_what_the_library_took() {
        for (open, base) in [(false, 4), (true, 3)] {
            let (r, mut p) = Plato::rig(&format!("turned-then-stop-{open}"), FakeHub::default());
            let reply = moved_with(&p, "reading");
            let (plan, manifest) = p.receive(&r, reply.clone());
            if open {
                p.open_before_applying(&r, &plan, manifest);
            } else {
                p.apply(&plan, manifest, false);
            }
            p.read(&pos(0.8));
            p.lib.flush();

            let again = restarted(r, &mut p);
            let sent = p.sync(&again, reply, false);
            assert_eq!(
                positions(&sent),
                [Some(position_in(&p.v1, offset_of(&pos(0.8))))],
                "open: {open}"
            );
            assert_eq!(sent.updates[0].base_rev, base, "open: {open}");
        }
    }

    #[test]
    fn a_new_cycle_applied_before_a_stop_sends_nothing_back() {
        for (finished, status, at) in [
            (false, "unread", 0.0),
            (true, "unread", 0.0),
            (true, "reading", 0.3),
            (false, "reading", 0.3),
            (false, "read", 0.7),
        ] {
            let case = format!("finished: {finished}, received: {status}");
            let (r, mut p) = Plato::rig(
                &format!("cycle-then-stop-{finished}-{status}"),
                FakeHub::default(),
            );
            p.set_reader(ReaderInfo {
                current_page: offset_of(&pos(0.9)),
                finished,
                ..ReaderInfo::default()
            });
            let mut known = p.manifest.clone();
            if finished {
                known.documents[0].state.status = "read".into();
            }
            p.sync(&r, known, false);
            let mut reply = listed(&p.v1, 9, "other", position_in(&p.v1, offset_of(&pos(at))));
            reply.documents[0].state.cycle = 2;
            reply.documents[0].state.status = status.into();
            let (plan, manifest) = p.receive(&r, reply.clone());
            p.apply(&plan, manifest, false);

            let again = restarted(r, &mut p);
            let sent = p.sync(&again, reply, false);
            assert!(sent.updates.is_empty(), "{case}: {:?}", sent.updates);
        }
    }

    /// Opened after reader-hub's new cycle was adopted, its position one this copy can't hold.
    #[test]
    fn an_unappliable_new_cycle_received_as_the_book_opened_is_planned_again() {
        for finished in [false, true] {
            let (r, mut p) = Plato::rig(
                &format!("opened-late-unappliable-{finished}"),
                FakeHub::default(),
            );
            p.set_reader(ReaderInfo {
                current_page: offset_of(&pos(0.9)),
                finished,
                ..ReaderInfo::default()
            });
            let mut known = p.manifest.clone();
            if finished {
                known.documents[0].state.status = "read".into();
            }
            p.sync(&r, known, false);
            let mut reply = listed(&p.v1, 9, "other", position_in(&p.v1, offset_of(&pos(0.3))));
            reply.documents[0].state.cycle = 2;
            reply.documents[0].state.position.format = 2;
            let (plan, manifest) = p.receive(&r, reply.clone());
            p.open_before_applying(&r, &plan, manifest);

            for _ in 0..2 {
                let sent = p.sync(&r, reply.clone(), false);
                assert!(sent.updates.is_empty(), "{finished}: {:?}", sent.updates);
                assert!(!p.reader().unwrap().finished, "{finished}");
            }
            p.read(&pos(0.6));
            let sent = p.sync(&r, reply, false);
            assert_eq!(
                positions(&sent),
                [Some(position_in(&p.v1, offset_of(&pos(0.6))))],
                "{finished}"
            );
            assert_eq!(sent.updates[0].cycle, Some(2), "{finished}");
        }
    }

    #[test]
    fn a_sync_without_a_snapshot_plans_again_what_the_open_book_skipped() {
        let (r, mut p) = Plato::rig("opened-late-no-snapshot", FakeHub::default());
        let reply = moved_with(&p, "reading");
        let (plan, manifest) = p.receive(&r, reply.clone());
        open_d(&r);
        p.apply(&plan, manifest, true);
        close(&r);

        r.hub.replies.lock().unwrap().push_back(Ok(reply));
        r.send(MANUAL);
        let plan = loop {
            let n = r.notices.recv_timeout(Duration::from_secs(5));
            if let Notice::Applied(plan, _) = n.expect("a reply applied") {
                break plan;
            }
        };
        assert_eq!(plan.apply_position.len(), 1, "{plan:?}");
    }

    /// Plato stops with the plan's library on disk, before recording it.
    fn apply_unrecorded(p: &mut Plato, plan: &NativePlan, manifest: Reply) {
        let _ = plato::apply(&mut p.lib, plan, &manifest, None);
        p.lib.flush();
        p.manifest = manifest;
    }

    #[test]
    fn a_document_first_received_keeps_its_page_after_a_stop_before_the_record() {
        let (r, mut p) =
            Plato::rig_with("unrecorded-first", FakeHub::default(), |s| s.docs.clear());
        p.set_reader(ReaderInfo::default());
        p.lib.set_status(p.path(), SimpleStatus::New);
        let mut reply = listed(&p.v1, 0, "", position_in(&p.v1, 0));
        reply.documents[0].state.status = "unread".into();
        let (plan, manifest) = p.receive(&r, reply.clone());
        apply_unrecorded(&mut p, &plan, manifest);

        let again = restarted(r, &mut p);
        again.send(p.snapshot());
        p.read(&pos(0.5));
        let sent = p.sync(&again, reply, false);
        assert_eq!(
            positions(&sent),
            [Some(position_in(&p.v1, offset_of(&pos(0.5))))]
        );
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.5)));
    }

    #[test]
    fn a_new_cycle_applied_before_a_stop_before_the_record_sends_nothing_back() {
        for (status, format) in [("reading", 2), ("reading", 1), ("unread", 1), ("read", 1)] {
            let case = format!("received: {status}, format {format}");
            let (r, mut p) = Plato::rig(
                &format!("unrecorded-cycle-{status}-{format}"),
                FakeHub::default(),
            );
            p.set_reader(ReaderInfo {
                current_page: offset_of(&pos(0.9)),
                finished: true,
                ..ReaderInfo::default()
            });
            let mut known = p.manifest.clone();
            known.documents[0].state.status = "read".into();
            p.sync(&r, known, false);
            let mut reply = listed(&p.v1, 9, "other", position_in(&p.v1, offset_of(&pos(0.3))));
            reply.documents[0].state.cycle = 2;
            reply.documents[0].state.status = status.into();
            reply.documents[0].state.position.format = format;
            let (plan, manifest) = p.receive(&r, reply.clone());
            apply_unrecorded(&mut p, &plan, manifest);

            let again = restarted(r, &mut p);
            let sent = p.sync(&again, reply, false);
            assert!(sent.updates.is_empty(), "{case}: {:?}", sent.updates);
        }
    }

    /// The library still holds the old version: that it is "behind" is not that it took the plan.
    #[test]
    fn a_new_version_not_applied_before_a_stop_is_planned_again() {
        let (r, mut p) = Plato::rig("unapplied-new-version", FakeHub::default());
        let at = offset_of(&pos(0.7));
        let reply = listed("v2", 4, "other", position_in("v2", at));
        fs::copy(ARTICLE, r.dir.join(file_name("d", "v2"))).unwrap();
        p.receive(&r, reply.clone());

        let again = restarted(r, &mut p);
        let sent = p.sync(&again, reply, false);
        assert!(sent.updates.is_empty(), "{:?}", sent.updates);
        assert_eq!(p.reader().unwrap().current_page, at);
    }

    /// No `Snapshot` to compare with: planned again.
    #[test]
    fn a_sync_without_a_snapshot_after_a_restart_plans_again_what_was_not_recorded() {
        let (r, mut p) = Plato::rig("unrecorded-no-snapshot", FakeHub::default());
        let reply = moved_with(&p, "reading");
        p.receive(&r, reply.clone());

        let again = restarted(r, &mut p);
        again.hub.replies.lock().unwrap().push_back(Ok(reply));
        again.send(MANUAL);
        let plan = loop {
            let n = again.notices.recv_timeout(Duration::from_secs(5));
            if let Notice::Applied(plan, _) = n.expect("a reply applied") {
                break plan;
            }
        };
        assert_eq!(plan.apply_position.len(), 1, "{plan:?}");
    }

    /// Left by an earlier session, its higher number would cover this one's plans.
    #[test]
    fn a_record_of_an_earlier_session_is_forgotten_at_the_start() {
        let (r, mut p) = Plato::rig("stale-record", FakeHub::default());
        let stale = r#"{"plan":50,"skipped":[]}"#;
        fs::write(p.lib.home.join(".reader-hub-applied.json"), stale).unwrap();
        let r = restarted(r, &mut p);
        let reply = moved_with(&p, "read");
        p.receive(&r, reply.clone());

        let again = restarted(r, &mut p);
        let sent = p.sync(&again, reply, false);
        assert!(sent.updates.is_empty(), "{:?}", sent.updates);
        assert!(p.reader().unwrap().finished);
    }

    #[test]
    fn a_record_that_cannot_be_read_covers_no_plan() {
        let (r, mut p) = Plato::rig("garbled-record", FakeHub::default());
        let reply = moved_with(&p, "read");
        p.receive(&r, reply.clone());
        fs::write(p.lib.home.join(".reader-hub-applied.json"), "{\"plan\":1").unwrap();

        let again = restarted(r, &mut p);
        let sent = p.sync(&again, reply, false);
        assert!(sent.updates.is_empty(), "{:?}", sent.updates);
        assert!(p.reader().unwrap().finished);
    }

    #[test]
    fn a_page_turned_back_to_in_a_finished_book_is_sent() {
        // As the previous version left a finished book: no position.
        let (r, mut p) = Plato::rig_with("finished-turned-back", FakeHub::default(), |s| {
            let d = s.docs.get_mut("d").unwrap();
            d.local = LocalSnapshot {
                status: LocalStatus::Finished,
                position: None,
            };
            d.adopted.as_mut().unwrap().status = "read".into();
        });
        let mut reply = p.manifest.clone();
        reply.documents[0].state.status = "read".into();
        let finished_at = |fraction| ReaderInfo {
            current_page: offset_of(&pos(fraction)),
            finished: true,
            ..ReaderInfo::default()
        };

        p.set_reader(finished_at(0.9));
        let sent = p.sync(&r, reply.clone(), false);
        assert!(sent.updates.is_empty(), "{:?}", sent.updates);

        p.set_reader(finished_at(0.5));
        let sent = p.sync(&r, reply, false);
        assert_eq!(
            positions(&sent),
            [Some(position_in(&p.v1, offset_of(&pos(0.5))))]
        );
    }

    /// Marked unread then read elsewhere, at a position this Kobo can't convert: the page left
    /// on screen is not sent into that new cycle, a page turned there is.
    #[test]
    fn an_unappliable_position_of_a_new_cycle_is_not_answered_by_the_current_page() {
        for (finished, restart) in [(false, false), (true, false), (false, true), (true, true)] {
            let case = format!("finished: {finished}, restart: {restart}");
            let (mut r, mut p) = Plato::rig(
                &format!("new-cycle-{finished}-{restart}"),
                FakeHub::default(),
            );
            p.set_reader(ReaderInfo {
                current_page: offset_of(&pos(0.9)),
                finished,
                ..ReaderInfo::default()
            });
            let mut known = p.manifest.clone();
            if finished {
                known.documents[0].state.status = "read".into();
            }
            p.sync(&r, known, false);

            let elsewhere = Position {
                format: 2,
                ..position_in(&p.v1, offset_of(&pos(0.3)))
            };
            let mut reply = listed(&p.v1, 9, "other", elsewhere);
            reply.documents[0].state.cycle = 2;
            p.sync(&r, reply.clone(), false);
            if restart {
                p.lib.flush();
                r = restarted(r, &mut p);
                p.restart();
            }
            for _ in 0..2 {
                let sent = p.sync(&r, reply.clone(), false);
                assert!(sent.updates.is_empty(), "{case}: {:?}", sent.updates);
            }

            p.read(&pos(0.5));
            let sent = p.sync(&r, reply, false);
            assert_eq!(
                positions(&sent),
                [Some(position_in(&p.v1, offset_of(&pos(0.5))))],
                "{case}"
            );
            assert_eq!(sent.updates[0].cycle, Some(2), "{case}");
            assert_eq!(sent.updates[0].base_rev, 3, "{case}");
        }
    }

    /// `ARTICLE` as a damaged copy holds it: its one chapter has 0 bytes.
    fn empty_chapters(path: &Path) {
        let mut source = zip::ZipArchive::new(fs::File::open(ARTICLE).unwrap()).unwrap();
        let mut copy = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for i in 0..source.len() {
            let entry = source.by_index_raw(i).unwrap();
            if entry.name().unwrap() == "OEBPS/article.html" {
                copy.start_file(
                    "OEBPS/article.html",
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            } else {
                copy.raw_copy_file(entry).unwrap();
            }
        }
        copy.finish().unwrap();
    }

    #[test]
    fn a_position_in_an_empty_chapter_is_neither_applied_nor_answered() {
        let (r, mut p) = Plato::rig("empty-chapter", FakeHub::default());
        let file = r.dir.join(file_name("d", &p.v1));
        empty_chapters(&file);
        let reply = listed(&p.v1, 4, "other", position_in(&p.v1, offset_of(&pos(0.5))));
        for _ in 0..2 {
            let sent = p.sync(&r, reply.clone(), false);
            assert!(sent.updates.is_empty(), "{:?}", sent.updates);
        }
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.1)));

        // Repaired: the position kept by the server is applied, nothing to send back.
        fs::copy(ARTICLE, &file).unwrap();
        for _ in 0..2 {
            let sent = p.sync(&r, reply.clone(), false);
            assert!(sent.updates.is_empty(), "{:?}", sent.updates);
        }
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.5)));
    }

    /// reader-hub restored to a backup of the cycle before the one known here, first seen with
    /// the book open: the page read next ends up in the restored cycle.
    #[test]
    fn a_restored_earlier_cycle_seen_with_the_book_open_gets_the_page_read_next() {
        let (r, mut p) = Plato::rig("restored-cycle-open", FakeHub::default());
        let mut unread = listed(&p.v1, 4, "other", position_in(&p.v1, 0));
        (
            unread.documents[0].state.status,
            unread.documents[0].state.cycle,
        ) = ("unread".into(), 2);
        p.sync(&r, unread, false);
        let restored = listed(&p.v1, 3, "w0", position_in(&p.v1, offset_of(&pos(0.25))));
        p.sync(&r, restored.clone(), true);

        p.read(&pos(0.81));
        let sent = p.sync(&r, restored, false);
        assert_eq!(
            positions(&sent),
            [Some(position_in(&p.v1, offset_of(&pos(0.81))))]
        );
        assert_eq!(sent.updates[0].cycle, Some(1));
    }

    /// The library is read before the reply of the sync in flight reaches it: the position the
    /// reply brings must not be answered by the old page, nor a page turned later be lost.
    #[test]
    fn a_snapshot_older_than_the_reply_does_not_overwrite_what_it_moved() {
        let (hub, entered, release) = gated();
        let (r, mut p) = Plato::rig("snapshot-older", hub);
        let there = position_in(&p.v1, offset_of(&pos(0.7)));
        r.hub
            .replies
            .lock()
            .unwrap()
            .push_back(Ok(listed(&p.v1, 4, "other", there.clone())));
        r.send(AUTO);
        entered.recv().unwrap();
        r.send(p.snapshot());
        r.send(Command::Sleep {
            seq: 1,
            may_ask_wifi: false,
        });
        r.hub
            .replies
            .lock()
            .unwrap()
            .push_back(Ok(listed(&p.v1, 4, "other", there)));
        release.send(()).unwrap();
        entered.recv().unwrap();
        assert_eq!(r.hub.sent.lock().unwrap()[1].updates, []);
        release.send(()).unwrap();
        drop(release);

        for _ in 0..2 {
            let (plan, manifest) = loop {
                if let Notice::Applied(plan, manifest) =
                    r.notices.recv_timeout(Duration::from_secs(5)).unwrap()
                {
                    break (plan, manifest);
                }
            };
            p.apply(&plan, manifest, false);
        }
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.7)));
        let turned = offset_of(&pos(0.8));
        p.read(&pos(0.8));
        r.send(p.snapshot());
        let (_, state, ..) = r.finish();
        assert_eq!(state.queue.len(), 1, "{:?}", state.queue);
        assert_eq!(state.queue[0].position, Some(position_in(&p.v1, turned)));
        assert_eq!(state.queue[0].base_rev, 4);
    }

    /// A new version is announced while the old one is on screen: its pages keep being sent,
    /// and the last one is found again in the new version.
    fn pages_read_over_a_new_version(name: &str, foreign: bool) {
        let (r, mut p) = Plato::rig(name, FakeHub::default());
        let v1 = p.v1.clone();
        let other = position_in("v2", offset_of(&pos(0.2)));
        let announced = match foreign {
            true => listed("v2", 4, "other", other),
            false => listed("v2", 3, "w0", position_in("v2", offset_of(&pos(0.1)))),
        };
        assert!(p.sync(&r, announced.clone(), true).updates.is_empty());

        p.read(&pos(0.6));
        let turned = offset_of(&pos(0.6));
        r.hub.replies.lock().unwrap().push_back(Ok(announced));
        r.send(p.snapshot());
        r.send(MANUAL);
        let sent = loop {
            if let Notice::Applied(plan, manifest) =
                r.notices.recv_timeout(Duration::from_secs(5)).unwrap()
            {
                p.apply(&plan, manifest, true);
                break r.hub.sent.lock().unwrap().last().unwrap().clone();
            }
        };
        assert_eq!(positions(&sent), [Some(position_in(&v1, turned))]);

        // reader-hub keeps our page, the most advanced, converted into the new version.
        let rev = if foreign { 5 } else { 4 };
        let kept = listed("v2", rev, &sent.updates[0].id, position_in("v2", turned));
        assert!(p.sync(&r, kept, false).updates.is_empty());
        assert_eq!(p.path(), Path::new("d-v2.epub"));
        assert_eq!(p.reader().unwrap().current_page, turned);
    }

    /// `ARTICLE` with a paragraph added before its text, as a new extraction may hold it.
    fn longer_article(path: &Path) {
        use std::io::{Read, Write};
        let mut source = zip::ZipArchive::new(fs::File::open(ARTICLE).unwrap()).unwrap();
        let mut copy = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for i in 0..source.len() {
            let mut entry = source.by_index(i).unwrap();
            let name = entry.name().unwrap().to_string();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            if name == "OEBPS/article.html" {
                let added = format!("<body><p>{}</p>", "ajout ".repeat(300));
                text = text.replacen("<body>", &added, 1);
            }
            copy.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            copy.write_all(text.as_bytes()).unwrap();
        }
        copy.finish().unwrap();
    }

    /// The server's position, unchanged but now in the new version, is where Plato goes: the
    /// old version's offset is another place there, not a page turned to.
    #[test]
    fn a_new_version_moves_plato_to_the_position_kept_by_the_server() {
        fn half_way(s: &mut ClientState) {
            let d = s.docs.get_mut("d").unwrap();
            let at = position_in(&article_version(), offset_of(&pos(0.5)));
            d.adopted.as_mut().unwrap().position = at.clone();
            d.local.position = Some(at);
        }
        let own: fn(&mut ClientState) = half_way;
        let other: fn(&mut ClientState) = |s| {
            half_way(s);
            s.docs.get_mut("d").unwrap().last_write_id.clear();
        };
        for (case, change) in [("own", own), ("other", other)] {
            let (r, mut p) = Plato::rig_with(&format!("longer-{case}"), FakeHub::default(), change);
            p.read(&pos(0.5));
            let v2 = r.dir.join(file_name("d", "v2"));
            longer_article(&v2);
            let kept = position_in("v2", offset_of(&pos(0.5)));
            let there = epub::to_native(&mut EpubDocument::new(&v2).unwrap(), &kept).unwrap();
            let reply = listed("v2", 3, "w0", kept);

            p.sync(&r, reply.clone(), false);
            let sent = p.sync(&r, reply, false);

            assert!(sent.updates.is_empty(), "{case}: {:?}", sent.updates);
            assert_eq!(p.reader().unwrap().current_page, there, "{case}");
        }
    }

    #[test]
    fn a_position_plato_cannot_go_to_in_a_new_version_takes_only_one_page_as_reference() {
        for (case, rev, write) in [("own", 3, "w0"), ("other", 4, "other")] {
            let (r, mut p) = Plato::rig(&format!("nowhere-{case}"), FakeHub::default());
            fs::copy(ARTICLE, r.dir.join(file_name("d", "v2"))).unwrap();
            let mut nowhere = position_in("v2", offset_of(&pos(0.1)));
            nowhere.spine = 99;
            let reply = listed("v2", rev, write, nowhere);
            p.sync(&r, reply.clone(), false);

            let sent: Vec<_> = [0.3, 0.5, 0.7, 0.9]
                .iter()
                .map(|&at| {
                    p.read(&pos(at));
                    positions(&p.sync(&r, reply.clone(), false))
                })
                .collect();

            let page = |at| vec![Some(position_in("v2", offset_of(&pos(at))))];
            assert_eq!(sent, [vec![], page(0.5), page(0.7), page(0.9)], "{case}");
        }
    }

    #[test]
    fn a_server_restored_while_the_old_version_is_open_gets_our_page_back() {
        let (r, mut p) = Plato::rig("restored-old-open", FakeHub::default());
        let announced = listed("v2", 3, "w0", position_in("v2", offset_of(&pos(0.1))));
        p.sync(&r, announced, true);
        p.read(&pos(0.6));
        r.send(p.snapshot());
        let write = (0..1000)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(5));
                r.store.lock().unwrap().queue.first().map(|u| u.id.clone())
            })
            .expect("a page queued");
        let read = offset_of(&pos(0.6));
        p.sync(&r, listed("v2", 5, &write, position_in("v2", read)), true);

        let behind = position_in("v2", offset_of(&pos(0.2)));
        let restored = listed("v2", 4, "other", behind);
        fs::copy(ARTICLE, r.dir.join(file_name("d", "v2"))).unwrap();
        p.sync(&r, restored.clone(), false);
        assert_eq!(p.reader().unwrap().current_page, read);
        let sent = p.sync(&r, restored, false);
        assert_eq!(positions(&sent), [Some(position_in("v2", read))]);
        assert_eq!(sent.updates[0].base_rev, 0);
    }

    #[test]
    fn pages_read_over_a_new_version_are_sent() {
        pages_read_over_a_new_version("new-version", false);
    }

    #[test]
    fn pages_read_over_a_new_version_beat_a_position_received_with_it() {
        pages_read_over_a_new_version("new-version-foreign", true);
    }

    #[test]
    fn an_unmoved_old_version_sends_nothing() {
        let (r, mut p) = Plato::rig("old-unmoved", FakeHub::default());
        let v1 = p.v1.clone();
        let foreign = listed("v2", 4, "other", position_in("v2", offset_of(&pos(0.2))));
        // Announced, then seen again: the position received is left pending.
        for _ in 0..3 {
            assert!(p.sync(&r, foreign.clone(), true).updates.is_empty());
        }
        assert_eq!(
            r.store.lock().unwrap().docs["d"]
                .adopted
                .as_ref()
                .unwrap()
                .position_rev,
            3
        );

        // A page turned, then acknowledged: reader-hub converted it. Still not adopted while
        // the old version is open, then applied once it is closed.
        p.read(&pos(0.6));
        r.send(p.snapshot());
        let write = (0..1000)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(5));
                r.store.lock().unwrap().queue.first().map(|u| u.id.clone())
            })
            .expect("a page queued");
        let translated = offset_of(&pos(0.6)) + 1;
        let ack = listed("v2", 5, &write, position_in("v2", translated));
        assert_eq!(
            positions(&p.sync(&r, ack.clone(), true)),
            [Some(position_in(&v1, offset_of(&pos(0.6))))]
        );
        assert!(p.sync(&r, ack.clone(), true).updates.is_empty());
        fs::copy(ARTICLE, r.dir.join(file_name("d", "v2"))).unwrap();
        for _ in 0..2 {
            assert!(p.sync(&r, ack.clone(), false).updates.is_empty());
        }
        assert_eq!(p.reader().unwrap().current_page, translated);
    }

    /// The new version's position was adopted but never reached the library (Plato stopped in
    /// between): the old page is not read as a page turned.
    #[test]
    fn a_position_known_in_the_new_version_is_not_answered_by_the_old_page() {
        let (r, mut p) = Plato::rig("old-known-newer", FakeHub::default());
        let known = position_in("v2", offset_of(&pos(0.7)));
        let (_, mut state, ..) = r.finish();
        let d = state.docs.get_mut("d").unwrap();
        d.adopted.as_mut().unwrap().position = known.clone();
        d.local.position = Some(known.clone());
        state.manifest = Some(listed("v2", 3, "w0", known.clone()));
        p.manifest = state.manifest.clone().unwrap();
        let r = rig(
            "old-known-newer-after",
            state,
            WIFI_WAIT,
            FakeHub::default(),
        );
        fs::copy(ARTICLE, r.dir.join(file_name("d", &p.v1))).unwrap();
        r.send(p.snapshot());
        let (_, state, ..) = r.finish();
        assert!(state.queue.is_empty(), "{:?}", state.queue);
        assert_eq!(state.docs["d"].local.position, Some(known));
    }

    #[test]
    fn a_closed_book_whose_new_version_failed_to_download_keeps_its_page() {
        let hub = FakeHub::default();
        hub.cut.lock().unwrap().insert("v2".into());
        let (r, mut p) = Plato::rig("old-download-failed", hub);
        let v1 = p.v1.clone();
        let foreign = listed("v2", 4, "other", position_in("v2", offset_of(&pos(0.2))));
        assert!(p.sync(&r, foreign.clone(), false).updates.is_empty());
        assert_eq!(p.path(), PathBuf::from(file_name("d", &v1)));

        // Still the old version, and unmoved: nothing to send, the page stays.
        r.hub.cut.lock().unwrap().insert("v2".into());
        assert!(p.sync(&r, foreign.clone(), false).updates.is_empty());
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.1)));

        p.read(&pos(0.6));
        r.hub.cut.lock().unwrap().insert("v2".into());
        let sent = p.sync(&r, foreign, false);
        assert_eq!(
            positions(&sent),
            [Some(position_in(&v1, offset_of(&pos(0.6))))]
        );
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.6)));
    }

    #[test]
    fn the_status_of_an_old_version_is_not_a_gesture() {
        let finished = ReaderInfo {
            finished: true,
            ..ReaderInfo::default()
        };
        for (name, status, reader, local) in [
            (
                "old-finished",
                "read",
                Some(finished),
                LocalStatus::Finished,
            ),
            ("old-new", "unread", None, LocalStatus::New),
        ] {
            let (r, mut p) = Plato::rig(name, FakeHub::default());
            let mut state = r.store.lock().unwrap().clone();
            r.finish();
            let d = state.docs.get_mut("d").unwrap();
            d.local = LocalSnapshot {
                status: local,
                position: None,
            };
            d.adopted.as_mut().unwrap().status = status.into();
            let r = rig(
                &format!("{name}-after"),
                state,
                WIFI_WAIT,
                FakeHub::default(),
            );
            fs::copy(ARTICLE, r.dir.join(file_name("d", &p.v1))).unwrap();
            match reader {
                Some(reader) => p.set_reader(reader),
                None => p.lib.db.values_mut().for_each(|i| i.reader = None),
            }
            let mut newer = listed("v2", 3, "w0", position_in("v2", 0));
            newer.documents[0].state.status = status.into();
            for _ in 0..2 {
                let sent = p.sync(&r, newer.clone(), true);
                assert!(sent.updates.is_empty(), "{name}: {:?}", sent.updates);
            }
        }
    }

    impl Plato {
        /// The reading state file of "d".
        fn state_file(&self) -> PathBuf {
            let fp = self.lib.paths[&self.path()];
            self.lib
                .home
                .join(READING_STATES_DIRNAME)
                .join(format!("{fp}.json"))
        }

        /// reader-kobo starting again on what is on disk.
        fn restart(&mut self) {
            self.lib = Library::new(self.lib.home.clone()).unwrap();
        }
    }

    /// Nothing to take back: the book is then read and synced like any other.
    #[test]
    fn an_unreadable_state_of_a_book_unread_at_the_hub_does_not_stay_lost() {
        let (r, mut p) = Plato::rig("lost-unread-then-read", FakeHub::default());
        p.lib.flush();
        fs::write(p.state_file(), "{").unwrap();
        p.restart();
        let mut m = listed(&p.v1, 3, "w0", position_in(&p.v1, 0));
        (m.documents[0].state.status, m.documents[0].state.cycle) = ("unread".into(), 2);
        for _ in 0..2 {
            assert!(p.sync(&r, m.clone(), false).updates.is_empty());
            p.lib.flush();
            // What the interface tells after applying a reply.
            let mut docs = plato::local_docs(&p.lib, &p.manifest);
            docs.retain(|d| d.lost);
            r.send(Command::Snapshot {
                docs,
                applied: p.applied,
            });
        }
        p.read(&pos(0.5));
        let sent = p.sync(&r, m, false);
        assert_eq!(
            positions(&sent),
            [Some(position_in(&p.v1, offset_of(&pos(0.5))))]
        );
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.5)));
    }

    /// The list lost too, the book comes back with the reply: forgetting the adopted unread
    /// would leave the reading known before, and the book, looking new, would send an unread.
    #[test]
    fn an_unread_at_the_hub_is_not_sent_back_after_a_lost_list_and_state() {
        let (r, mut p) = Plato::rig("lost-list-unread", FakeHub::default());
        let mut unread = listed(&p.v1, 3, "w0", position_in(&p.v1, 0));
        unread.documents[0].state.status = "unread".into();
        p.lib.flush();
        fs::write(p.state_file(), "{").unwrap();
        fs::write(p.lib.home.join(METADATA_FILENAME), "{").unwrap();
        p.restart();
        assert!(p.sync(&r, unread, false).updates.is_empty());
        p.lib.flush();
        // Another e-reader reads it.
        let read = listed(&p.v1, 4, "other", position_in(&p.v1, offset_of(&pos(0.5))));
        for _ in 0..2 {
            let sent = p.sync(&r, read.clone(), false);
            assert!(sent.updates.is_empty(), "{:?}", sent.updates);
            p.lib.flush();
        }
        assert_eq!(p.reader().unwrap().current_page, offset_of(&pos(0.5)));
    }

    /// The adopted "unread" is no proof that reader-hub has nothing of the book: it holds our
    /// position once the book was synced open, or is about to get it from the queue.
    #[test]
    fn a_first_read_that_reader_hub_has_or_is_due_is_taken_back() {
        for synced_open in [true, false] {
            let (r, mut p) = Plato::rig(
                &format!("lost-first-read-{synced_open}"),
                FakeHub::default(),
            );
            let mut unread = listed(&p.v1, 3, "w0", position_in(&p.v1, 0));
            (
                unread.documents[0].state.status,
                unread.documents[0].state.cycle,
            ) = ("unread".into(), 2);
            assert!(p.sync(&r, unread, false).updates.is_empty());
            p.read(&pos(0.5));
            if synced_open {
                open_d(&r);
            }
            r.send(p.snapshot());
            let end = Instant::now() + Duration::from_secs(5);
            let sent = loop {
                if let Some(u) = r.store.lock().unwrap().queue.last().cloned() {
                    break u;
                }
                assert!(Instant::now() < end, "nothing queued");
                std::thread::sleep(Duration::from_millis(5));
            };
            // What reader-hub answers once it has that position.
            let mut mine = listed(&p.v1, 4, &sent.id, sent.position.unwrap());
            mine.documents[0].state.cycle = 2;
            if synced_open {
                p.sync(&r, mine.clone(), true);
            }
            p.lib.flush();
            fs::write(p.state_file(), "{").unwrap();
            p.restart();
            for n in 0..3 {
                let batch = p.sync(&r, mine.clone(), false);
                // A position still queued goes out once; nothing else does.
                let due = usize::from(!synced_open && n == 0);
                assert_eq!(
                    batch.updates.len(),
                    due,
                    "open: {synced_open}: {:?}",
                    batch.updates
                );
                p.lib.flush();
            }
            let page = p.reader().map(|r| r.current_page);
            assert_eq!(page, Some(offset_of(&pos(0.5))), "open: {synced_open}");
        }
    }

    #[test]
    fn an_unreadable_reading_state_is_not_an_unread_and_takes_back_the_known_one() {
        use std::os::unix::fs::PermissionsExt;
        for (name, status, denied) in [
            ("lost-content", "reading", false),
            ("lost-denied", "reading", true),
            ("lost-finished", "read", false),
        ] {
            let (r, mut p) = Plato::rig(name, FakeHub::default());
            let mut known = listed(&p.v1, 3, "w0", position_in(&p.v1, offset_of(&pos(0.1))));
            known.documents[0].state.status = status.into();
            assert!(p.sync(&r, known.clone(), false).updates.is_empty());
            p.lib.flush();
            let file = p.state_file();
            fs::write(&file, "{").unwrap();
            if denied {
                fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
            }
            // Twice, for a stop before anything was told of it.
            p.restart();
            p.restart();

            let sent = p.sync(&r, known.clone(), false);
            assert!(sent.updates.is_empty(), "{name}: {:?}", sent.updates);
            let reader = p.reader().expect("the state reader-hub knows");
            assert_eq!(reader.current_page, offset_of(&pos(0.1)), "{name}");
            assert_eq!(reader.finished, status == "read", "{name}");
            p.lib.flush();
            assert!(
                p.sync(&r, known.clone(), false).updates.is_empty(),
                "{name}"
            );
            let bad = PathBuf::from(format!("{}.bad", file.display()));
            fs::set_permissions(&bad, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(fs::read_to_string(bad).unwrap(), "{", "{name}");
            p.restart();
            assert_eq!(
                p.reader().unwrap().current_page,
                offset_of(&pos(0.1)),
                "{name}"
            );

            // « Marquer comme non lu » by the reader is still told.
            let path = p.path();
            p.lib.set_status(path, SimpleStatus::New);
            let sent = p.sync(&r, known, false);
            let kinds: Vec<_> = sent.updates.iter().map(|u| u.kind.clone()).collect();
            assert_eq!(kinds, [Kind::MarkUnread], "{name}");
        }
    }

    /// An unread from another e-reader (« Marquer comme non lu », an article unarchived, a book reopened
    /// and closed at its first page) or made here: the annotations stay, nothing more is sent.
    #[test]
    fn an_unread_keeps_the_annotations_and_sends_nothing_back() {
        for (name, finished, elsewhere) in [
            ("annotated-unread-reading", false, true),
            ("annotated-unread-finished", true, true),
            ("annotated-unread-here", false, false),
        ] {
            let (r, mut p) = Plato::rig(name, FakeHub::default());
            p.set_reader(ReaderInfo {
                current_page: offset_of(&pos(0.1)),
                finished,
                annotations: vec![Default::default()],
                ..ReaderInfo::default()
            });
            let known = listed(&p.v1, 3, "w0", position_in(&p.v1, 0));
            p.sync(&r, known.clone(), false);
            let mut reply = known;
            if elsewhere {
                reply.documents[0].state.status = "unread".into();
                reply.documents[0].state.cycle = 2;
            } else {
                let path = p.path();
                p.lib.set_status(path, SimpleStatus::New);
                let sent = p.sync(&r, reply.clone(), false);
                let kinds: Vec<_> = sent.updates.iter().map(|u| u.kind.clone()).collect();
                assert_eq!(kinds, [Kind::MarkUnread], "{name}");
                reply.documents[0].state.status = "unread".into();
                reply.documents[0].state.cycle = 2;
            }
            p.sync(&r, reply.clone(), false);
            for _ in 0..2 {
                let sent = p.sync(&r, reply.clone(), false);
                assert!(sent.updates.is_empty(), "{name}: {:?}", sent.updates);
            }
            p.lib.flush();
            p.restart();
            let info = p.lib.db.values().next().unwrap();
            assert_eq!(info.simple_status(), SimpleStatus::New, "{name}");
            let reader = p.reader().expect("annotations kept");
            assert_eq!(reader.annotations.len(), 1, "{name}");
            assert_eq!(reader.current_page, 0, "{name}");
        }
    }

    /// The worker records the unread at once: the disk must not still hold the old reading,
    /// taken at the next start for a new gesture.
    #[test]
    fn an_unread_of_an_annotated_book_survives_a_stop_without_flush() {
        for (name, finished) in [
            ("annotated-unread-stop-reading", false),
            ("annotated-unread-stop-finished", true),
        ] {
            let (r, mut p) = Plato::rig(name, FakeHub::default());
            p.set_reader(ReaderInfo {
                current_page: offset_of(&pos(0.6)),
                finished,
                annotations: vec![Default::default()],
                ..ReaderInfo::default()
            });
            let known = listed(&p.v1, 3, "w0", position_in(&p.v1, 0));
            p.sync(&r, known.clone(), false);
            p.lib.flush();

            let path = p.path();
            // What the list's gesture does.
            p.lib.set_status(path, SimpleStatus::New);
            p.lib.flush_reading_states();
            r.send(p.snapshot());
            p.restart();

            let sent = p.sync(&r, known, false);
            let kinds: Vec<_> = sent.updates.iter().map(|u| u.kind.clone()).collect();
            assert_eq!(kinds, [Kind::MarkUnread], "{name}");
        }
    }

    /// Nothing was read in it: reader-hub, restored to an earlier cycle, is not sent its start.
    #[test]
    fn a_book_left_at_its_start_takes_the_position_of_an_earlier_cycle() {
        let (r, mut p) = Plato::rig("at-start-restored", FakeHub::default());
        let mut unread = listed(&p.v1, 4, "w1", position_in(&p.v1, 0));
        (
            unread.documents[0].state.status,
            unread.documents[0].state.cycle,
        ) = ("unread".into(), 2);
        p.sync(&r, unread.clone(), false);
        p.set_reader(ReaderInfo {
            at_start: true,
            ..ReaderInfo::default()
        });
        let sent = p.sync(&r, unread, false);
        assert!(sent.updates.is_empty(), "{:?}", sent.updates);

        let mut restored = listed(&p.v1, 3, "w0", position_in(&p.v1, offset_of(&pos(0.5))));
        restored.documents[0].state.status = "reading".into();
        restored.documents[0].state.cycle = 1;
        for _ in 0..2 {
            let sent = p.sync(&r, restored.clone(), false);
            assert!(sent.updates.is_empty(), "{:?}", sent.updates);
            p.lib.flush();
        }
        let reader = p.reader().unwrap();
        assert_eq!(reader.current_page, offset_of(&pos(0.5)));
        let info = p.lib.db.values().next().unwrap();
        assert_eq!(info.simple_status(), SimpleStatus::Reading);
    }

    /// reader-hub says unread: nothing comes back, and the book is still not told unread.
    #[test]
    fn an_unreadable_state_of_a_book_unread_elsewhere_stays_untold() {
        let (r, mut p) = Plato::rig("lost-unread", FakeHub::default());
        p.lib.flush();
        fs::write(p.state_file(), "").unwrap();
        p.restart();
        let unread = listed(&p.v1, 3, "w0", position_in(&p.v1, 0));
        let mut unread_elsewhere = unread.clone();
        unread_elsewhere.documents[0].state.status = "unread".into();
        unread_elsewhere.documents[0].state.cycle = 2;
        for _ in 0..2 {
            assert!(p
                .sync(&r, unread_elsewhere.clone(), false)
                .updates
                .is_empty());
        }
        assert!(p.reader().is_none());
    }

    /// The list set aside, then a new version of a book whose state is unreadable: the new one
    /// is not told unread, and takes back what reader-hub knows.
    #[test]
    fn a_lost_state_follows_its_book_to_a_new_version_after_a_lost_list() {
        for by_import in [false, true] {
            let (r, mut p) = Plato::rig(
                if by_import {
                    "lost-both-import"
                } else {
                    "lost-both"
                },
                FakeHub::default(),
            );
            p.lib.flush();
            fs::write(p.state_file(), "{").unwrap();
            fs::write(p.lib.home.join(METADATA_FILENAME), "{").unwrap();
            let v2 = "000000000002";
            let new = p.lib.home.join(file_name("d", v2));
            fs::copy(ARTICLE, &new).unwrap();
            fs::File::options()
                .write(true)
                .open(&new)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(400_000_000))
                .unwrap();
            p.restart();
            if by_import {
                p.lib.import(&ImportSettings::default());
            }
            let read = offset_of(&pos(0.1));
            let reply = listed(v2, 3, "w0", position_in(v2, read));
            for pass in 0..3 {
                let sent = p.sync(&r, reply.clone(), false);
                assert!(
                    sent.updates.is_empty(),
                    "by import: {by_import}, pass {pass}: {:?}",
                    sent.updates
                );
                p.lib.flush();
                p.restart();
            }
            assert_eq!(
                p.path(),
                PathBuf::from(file_name("d", v2)),
                "by import: {by_import}"
            );
            assert_eq!(
                p.reader().expect("the state reader-hub knows").current_page,
                read
            );
            let bad = PathBuf::from(format!("{}.bad", p.state_file().display()));
            assert_eq!(
                fs::read_to_string(bad).unwrap(),
                "{",
                "by import: {by_import}"
            );
        }
    }

    #[test]
    fn a_position_of_another_version_than_the_open_one_is_not_proposed() {
        let (r, mut p) = Plato::rig("other-version", FakeHub::default());
        // The new version is on disk, the old one still the one open.
        fs::copy(ARTICLE, r.dir.join("d-v2.epub")).unwrap();
        let foreign = listed("v2", 4, "other", position_in("v2", offset_of(&pos(0.2))));
        // `sync` panics on a proposal; the second pass reads the old version under the new manifest.
        for _ in 0..2 {
            assert!(p.sync(&r, foreign.clone(), true).updates.is_empty());
        }
        assert_eq!(
            r.store.lock().unwrap().docs["d"]
                .adopted
                .as_ref()
                .unwrap()
                .position_rev,
            3
        );
    }

    #[test]
    fn book_opened_during_downloads_stays_deferred() {
        let (fetch, fetching, release) = gate();
        let hub = FakeHub {
            fetch_gate: Some(fetch),
            ..FakeHub::default()
        };
        let r = rig_holding_d(
            "open-download",
            reading(),
            hub,
            &[moved_elsewhere(pos(0.5))],
        );
        r.send(AUTO);
        fetching.recv().unwrap();
        let _ = r.open.lock().unwrap().open("d".into());
        release.send(()).unwrap();
        drop(release);
        let (notices, state, ..) = r.finish();

        let plan = &plans(&notices)[0];
        assert!(
            plan.apply_position.iter().all(|(id, ..)| id != "d"),
            "{plan:?}"
        );
        assert!(
            plan.apply_status.iter().all(|(id, _)| id != "d"),
            "{plan:?}"
        );
        assert_eq!(state.docs["d"].adopted.as_ref().unwrap().position_rev, 3);
    }

    #[test]
    fn book_opened_during_the_request_is_proposed() {
        let (hub, entered, release) = gated();
        let r = rig_holding_d(
            "propose-opened",
            reading(),
            hub,
            &[moved_elsewhere(pos(0.5))],
        );
        r.send(MANUAL);
        entered.recv().unwrap();
        let _ = r.open.lock().unwrap().open("d".into());
        release.send(()).unwrap();
        drop(release);
        let (notices, ..) = r.finish();
        assert!(proposed(&notices), "{notices:?}");
    }

    const OPENED: Command = Command::Opened {
        seq: 1,
        may_ask_wifi: true,
    };

    /// What the UI does as a reader opens "d": the position the running pass holds for it.
    fn reader_opens_d(r: &Rig) -> Option<Proposal> {
        let received = r.open.lock().unwrap().open("d".into());
        r.send(OPENED);
        received
    }

    fn proposals(notices: &[Notice]) -> usize {
        notices
            .iter()
            .filter(|n| matches!(n, Notice::Proposed(_)))
            .count()
    }

    /// Whether `Proposed` came before the first download.
    fn proposed_before_downloading(notices: &[Notice]) -> bool {
        let first = |is: fn(&Notice) -> bool| notices.iter().position(is);
        let proposal = first(|n| matches!(n, Notice::Proposed(_)));
        let download =
            first(|n| matches!(n, Notice::Status(StatusLine::Downloading { .. }))).unwrap();
        proposal.is_some_and(|p| p < download)
    }

    /// The interface holds the "Wi-Fi connected" message back until then.
    #[test]
    fn every_opening_is_answered() {
        let recent = ClientState {
            last_sync: Some(SyncOutcome {
                at: clock::rfc3339(&clock::now()),
                result: SyncResult::Ok,
            }),
            ..reading()
        };
        let cases = [
            ("open-done-ok", reading(), None, Some("synced")),
            (
                "open-done-refused",
                reading(),
                Some(HubError::Unauthorized),
                Some("refused"),
            ),
            ("open-done-recent", recent, None, None),
        ];
        for (name, state, error, expected) in cases {
            let hub = FakeHub::default();
            if let Some(e) = error {
                hub.replies.lock().unwrap().push_back(Err(e));
            }
            let r = rig_holding_d(name, state, hub, &[moved_elsewhere(pos(0.5))]);
            reader_opens_d(&r);
            let (notices, ..) = r.finish();
            assert_eq!(openings_told(&notices), [expected], "{name}");
        }

        // Paused, no sync takes place.
        let r = paused("open-done-paused");
        reader_opens_d(&r);
        let (notices, ..) = r.finish();
        assert_eq!(openings_told(&notices), [None], "paused");

        // Opened during the Wi-Fi wait: the sync waiting answers it.
        let r = rig("open-done-in-wait", reading(), WIFI_WAIT, offline_hub());
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        reader_opens_d(&r);
        r.send(NET_UP);
        let (notices, ..) = r.finish();
        assert_eq!(openings_told(&notices), [Some("synced")], "in wait");
    }

    /// What each answer to the opening 1 reports.
    fn openings_told(notices: &[Notice]) -> Vec<Option<&'static str>> {
        notices
            .iter()
            .filter_map(|n| match n {
                Notice::OpenDone(1, s) => Some(s.as_ref().map(|s| match s {
                    StatusLine::SyncedAt(..) => "synced",
                    StatusLine::Unauthorized => "refused",
                    _ => "other",
                })),
                _ => None,
            })
            .collect()
    }

    /// The book is open when the request leaves, its `Opened` still queued behind the sync.
    #[test]
    fn book_opened_before_the_request_leaves_is_proposed_before_downloading() {
        let r = rig_holding_d(
            "opened-queued",
            reading(),
            FakeHub::default(),
            &[moved_elsewhere(pos(0.5))],
        );
        let _ = r.open.lock().unwrap().open("d".into());
        r.send(AUTO);
        r.send(OPENED);
        let (notices, ..) = r.finish();
        assert_eq!(proposals(&notices), 1, "{notices:?}");
        assert!(proposed_before_downloading(&notices), "{notices:?}");
    }

    #[test]
    fn automatic_sync_after_an_opening_stays_silent() {
        let state = ClientState {
            last_sync: Some(SyncOutcome {
                at: clock::rfc3339(&clock::now()),
                result: SyncResult::Ok,
            }),
            ..reading()
        };
        let r = rig_holding_d(
            "opened-then-auto",
            state,
            FakeHub::default(),
            &[moved_elsewhere(pos(0.5))],
        );
        reader_opens_d(&r);
        r.send(AUTO);
        let (notices, ..) = r.finish();
        assert_eq!(proposals(&notices), 0, "{notices:?}");
    }

    #[test]
    fn opening_merged_with_an_automatic_sync_proposes() {
        let (hub, entered, release) = gated();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::Unreachable));
        let r = rig_holding_d(
            "opened-merged",
            reading(),
            hub,
            &[moved_elsewhere(pos(0.5))],
        );
        r.send(AUTO);
        entered.recv().unwrap();
        reader_opens_d(&r);
        r.send(AUTO);
        release.send(()).unwrap();
        drop(release);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert!(proposed(&notices), "{notices:?}");
    }

    #[test]
    fn positions_received_by_a_finished_pass_are_dropped() {
        let r = rig_holding_d(
            "dropped",
            reading(),
            FakeHub::default(),
            &[moved_elsewhere(pos(0.5))],
        );
        r.send(AUTO);
        wait_synced(&r, &mut Vec::new());
        assert_eq!(r.open.lock().unwrap().open("d".into()), None);
    }

    #[test]
    fn the_minute_runs_from_the_reply_not_from_the_downloads() {
        let (fetch, fetching, release) = gate();
        let hub = FakeHub {
            fetch_gate: Some(fetch),
            ..FakeHub::default()
        };
        let timing = Timing {
            fresh: Duration::from_millis(300),
            ..Timing::default()
        };
        let r = rig_timing("fresh-reply", reading(), hub, timing);
        r.send(AUTO);
        fetching.recv().unwrap();
        thread::sleep(Duration::from_millis(500));
        release.send(()).unwrap();
        drop(release);
        wait_synced(&r, &mut Vec::new());
        reader_opens_d(&r);
        let (_, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
    }

    #[test]
    fn book_opened_and_closed_during_downloads_stays_deferred() {
        let (fetch, fetching, release) = gate();
        let hub = FakeHub {
            fetch_gate: Some(fetch),
            ..FakeHub::default()
        };
        let r = rig_holding_d(
            "opened-closed",
            reading(),
            hub,
            &[moved_elsewhere(pos(0.5))],
        );
        r.send(AUTO);
        fetching.recv().unwrap();
        // As if nothing had been received for it.
        r.open.lock().unwrap().received.clear();
        let _ = r.open.lock().unwrap().open("d".into());
        close(&r);
        release.send(()).unwrap();
        drop(release);
        let (notices, ..) = r.finish();
        assert!(plans(&notices)[0]
            .apply_position
            .iter()
            .all(|(id, ..)| id != "d"));
    }

    #[test]
    fn book_opened_during_an_automatic_request_is_proposed() {
        let (hub, entered, release) = gated();
        let r = rig_holding_d("opened-auto", reading(), hub, &[moved_elsewhere(pos(0.5))]);
        r.send(AUTO);
        entered.recv().unwrap();
        assert_eq!(reader_opens_d(&r), None);
        release.send(()).unwrap();
        drop(release);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(proposals(&notices), 1, "{notices:?}");
        assert!(proposed_before_downloading(&notices), "{notices:?}");
        assert_eq!(hub.sent.lock().unwrap().len(), 1);
    }

    #[test]
    fn book_opened_during_automatic_downloads_is_proposed_and_left_alone() {
        let (fetch, fetching, release) = gate();
        let hub = FakeHub {
            fetch_gate: Some(fetch),
            ..FakeHub::default()
        };
        let r = rig_holding_d(
            "opened-download",
            reading(),
            hub,
            &[moved_elsewhere(pos(0.5))],
        );
        r.send(AUTO);
        fetching.recv().unwrap();
        let received = reader_opens_d(&r).expect("the position received");
        assert_eq!(received.offset, offset_of(&pos(0.5)));
        // Closed before the pass ends: its answer may still be on its way.
        close(&r);
        release.send(()).unwrap();
        drop(release);
        let (notices, state, hub, _dir) = r.finish();
        assert_eq!(proposals(&notices), 0, "{notices:?}");
        assert!(plans(&notices)[0]
            .apply_position
            .iter()
            .all(|(id, ..)| id != "d"));
        assert_eq!(state.docs["d"].adopted.as_ref().unwrap().position_rev, 3);
        assert_eq!(hub.sent.lock().unwrap().len(), 1);
    }

    #[test]
    fn opening_after_a_recent_sync_asks_about_what_it_left_pending() {
        let r = rig_holding_d(
            "opened-recent",
            reading(),
            FakeHub::default(),
            &[moved_elsewhere(pos(0.5))],
        );
        // Deferred and silent: the book was open when the request left.
        open_d(&r);
        r.send(AUTO);
        let mut seen = Vec::new();
        wait_synced(&r, &mut seen);
        assert_eq!(proposals(&seen), 0, "{seen:?}");
        close(&r);
        reader_opens_d(&r);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(proposals(&notices), 1, "{notices:?}");
        assert_eq!(hub.sent.lock().unwrap().len(), 1);
    }

    #[test]
    fn age_reads_the_dates_written_before() {
        // Écrites par `to_rfc3339` de chrono.
        for at in [
            "2026-11-29T10:00:00+01:00",
            "2026-11-29T10:00:00.123456789+01:00",
        ] {
            let since = SystemTime::UNIX_EPOCH + Duration::from_secs(1_795_942_800);
            let before = SystemTime::now().duration_since(since).unwrap();
            let read = age(at).unwrap();
            let after = SystemTime::now().duration_since(since).unwrap();
            // Une seconde de marge pour les décimales de `at`.
            assert!(
                before <= read + Duration::from_secs(1) && read <= after,
                "{at}: {read:?}"
            );
        }
        for at in ["9000-01-01T00:00:00+00:00", "", "2026-11-29"] {
            assert_eq!(age(at), None, "{at}");
        }
    }

    #[test]
    fn opening_asks_reader_hub_unless_a_sync_just_succeeded() {
        let ago = |secs, result| SyncOutcome {
            at: clock::rfc3339(&(clock::now() - SignedDuration::from_secs(secs))),
            result,
        };
        for (name, last_sync, requests) in [
            ("never", None, 1),
            ("old", Some(ago(61, SyncResult::Ok)), 1),
            ("failed", Some(ago(1, SyncResult::Unreachable)), 1),
            ("clock-set-back", Some(ago(-3600, SyncResult::Ok)), 1),
            ("recent", Some(ago(50, SyncResult::Ok)), 0),
        ] {
            let state = ClientState {
                last_sync,
                ..reading()
            };
            let r = rig_holding_d(
                name,
                state,
                FakeHub::default(),
                &[moved_elsewhere(pos(0.5))],
            );
            reader_opens_d(&r);
            let (notices, _, hub, _dir) = r.finish();
            assert_eq!(hub.sent.lock().unwrap().len(), requests, "{name}");
            assert_eq!(proposals(&notices), requests, "{name}: {notices:?}");
            assert_eq!(fetched(&hub), 0, "{name}: downloaded");
        }
    }

    #[test]
    fn opening_during_a_wifi_wait_proposes() {
        let hub = offline_hub();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Ok(moved_elsewhere(pos(0.5))));
        let r = rig_holding_d("opened-wait", reading(), hub, &[]);
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        reader_opens_d(&r);
        r.send(NET_UP);
        let (notices, ..) = r.finish();
        assert_eq!(proposals(&notices), 1, "{notices:?}");
    }

    /// `NetUp` queued before the book closes: the request goes out again ahead of its page.
    #[test]
    fn book_closed_before_the_retry_after_a_wifi_wait_keeps_its_page() {
        let (hub, entered, release) = gated();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::NoNetwork));
        let local = pos(0.1);
        let turned = offset_of(&pos(0.3));
        let reply = moved_elsewhere(pos(0.5));
        let r = rig_holding_d("close-retry", read_at(local), hub, &[reply.clone(), reply]);
        open_d(&r);
        r.send(AUTO);
        entered.recv().unwrap();
        r.send(NET_UP);
        close(&r);
        r.send(page(turned));
        r.send(AUTO);
        release.send(()).unwrap();
        drop(release);
        let (notices, _, hub, _dir) = r.finish();

        let plan = &plans(&notices)[0];
        assert!(
            plan.apply_position.iter().all(|(id, ..)| id != "d"),
            "{plan:?}"
        );
        let sent = hub.sent.lock().unwrap();
        let last = &sent.last().unwrap().updates;
        assert_eq!(last.len(), 1, "{last:?}");
        assert_eq!(last[0].base_rev, 3);
        assert_eq!(offset_of(last[0].position.as_ref().unwrap()), turned);
    }

    #[test]
    fn automatic_sync_after_an_opening_during_a_wifi_wait_stays_silent() {
        let reply = moved_elsewhere(pos(0.5));
        let r = rig_holding_d(
            "opened-wait-then-auto",
            reading(),
            offline_hub(),
            &[reply.clone(), reply],
        );
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        reader_opens_d(&r);
        r.send(NET_UP);
        let mut seen = Vec::new();
        wait_synced(&r, &mut seen);
        assert_eq!(proposals(&seen), 1, "{seen:?}");
        r.send(AUTO);
        let (notices, ..) = r.finish();
        assert_eq!(proposals(&notices), 0, "{notices:?}");
    }

    #[test]
    fn the_open_book_is_asked_about_before_the_others_are_looked_at() {
        let mut state = reading();
        let other = state.docs["d"].clone();
        state.docs.insert("c".into(), other);
        let mut reply = moved_elsewhere(pos(0.5));
        let mut moved = reply.documents[0].clone();
        moved.id = "c".into();
        reply.documents.insert(0, moved);

        // How many positions of other books are already worked out when the question goes.
        let screen = Arc::new(std::sync::OnceLock::<Open>::new());
        let before = Arc::new(Mutex::new(None));
        let (open, seen) = (screen.clone(), before.clone());
        let hub = FakeHub::default();
        hub.replies.lock().unwrap().push_back(Ok(reply));
        let r = rig_hooked(
            "open-first",
            state,
            hub,
            FakeFirmware::default(),
            Timing::default(),
            move |n, _| {
                if let Notice::Proposed(_) = n {
                    let screen = open.get().unwrap().lock().unwrap();
                    *seen.lock().unwrap() = Some(screen.received.len());
                }
            },
        );
        screen.set(r.open.clone()).unwrap();
        for id in ["c", "d"] {
            fs::copy(ARTICLE, r.dir.join(format!("{id}-v1.epub"))).unwrap();
        }
        reader_opens_d(&r);
        r.finish();
        assert_eq!(*before.lock().unwrap(), Some(0));
    }

    #[test]
    fn opening_while_paused_or_closed_again_sends_nothing() {
        let r = paused("opened-paused");
        let before = sent(&r);
        reader_opens_d(&r);
        let (_, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), before);

        let r = rig("opened-closed", reading(), WIFI_WAIT, FakeHub::default());
        r.send(OPENED);
        let (notices, _, hub, _dir) = r.finish();
        assert!(notices.is_empty(), "{notices:?}");
        assert!(hub.sent.lock().unwrap().is_empty());
    }

    #[test]
    fn known_position_wins_over_the_manifest_one_on_the_same_page() {
        let known = pos(0.47);
        let server = pos(0.470001);
        let offset = offset_of(&known);
        assert_eq!(offset_of(&server), offset);
        let mut s = read_at(known.clone());
        s.manifest = Some(moved_elsewhere(server));
        let r = rig_holding_d("known-first", s, FakeHub::default(), &[]);
        r.send(page(offset));
        let (_, state, ..) = r.finish();
        assert!(state.queue.is_empty(), "{:?}", state.queue);
        assert_eq!(state.docs["d"].local.position, Some(known));
    }

    /// The reader answers, turns to `last` and closes the book while the sync that proposed
    /// is still downloading.
    fn answer_then_close(name: &str, choice: Choice, last: fn(&Proposal) -> usize) {
        let (fetch, fetching, release) = gate();
        let hub = FakeHub {
            fetch_gate: Some(fetch),
            ..FakeHub::default()
        };
        let reply = moved_elsewhere(pos(0.5));
        let r = rig_holding_d(name, read_at(pos(0.3)), hub, &[reply.clone(), reply]);
        open_d(&r);
        r.send(MANUAL);
        let proposal = wait_proposal(&r, &mut vec![]);
        fetching.recv().unwrap();
        close(&r);
        let offset = last(&proposal);
        r.send(Command::Answer(proposal, choice));
        r.send(page(offset));
        r.send(AUTO);
        release.send(()).unwrap();
        drop(release);
        let (_, _, hub, _dir) = r.finish();

        let sent = hub.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1].updates.len(), 1, "{:?}", sent[1].updates);
        let u = &sent[1].updates[0];
        assert_eq!(u.position, Some(article_at(offset)));
        assert_eq!(u.base_rev, 4);
    }

    #[test]
    fn answer_then_close_during_downloads_keeps_both() {
        answer_then_close("answer-go", Choice::Go, |p| p.offset + 200);
        answer_then_close("answer-stay", Choice::Stay, |_| offset_of(&pos(0.2)));
    }

    #[test]
    fn page_gone_to_reads_back_as_received() {
        let received = Position {
            fraction: 0.5004,
            approximate: false,
            ..pos(0.0)
        };
        let r = rig_holding_d(
            "answer-exact",
            reading(),
            FakeHub::default(),
            &[moved_elsewhere(received.clone())],
        );
        open_d(&r);
        // Already on that page as the sync starts: its own conversion is memoized.
        let offset = offset_of(&received);
        r.send(page(offset));
        r.send(MANUAL);
        let proposal = wait_proposal(&r, &mut vec![]);
        r.send(Command::Answer(proposal, Choice::Go));
        r.send(page(offset));
        let (_, state, ..) = r.finish();
        assert!(state.queue.is_empty(), "{:?}", state.queue);
        assert_eq!(state.docs["d"].local.position, Some(received));
    }

    fn manual_ends(notices: &[Notice]) -> Vec<StatusLine> {
        notices
            .iter()
            .filter_map(|n| match n {
                Notice::ManualDone(StatusLine::SyncedAt(..)) => Some(synced()),
                Notice::ManualDone(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn manual_done_closes_every_manual_sync() {
        let cases = [
            ("done-ok", None, synced()),
            (
                "done-unreachable",
                Some(HubError::Unreachable),
                StatusLine::Unreachable,
            ),
            (
                "done-unauthorized",
                Some(HubError::Unauthorized),
                StatusLine::Unauthorized,
            ),
            (
                "done-offline",
                Some(HubError::NoNetwork),
                StatusLine::Offline(1),
            ),
        ];
        for (name, error, end) in cases {
            for (command, expected) in [(MANUAL, vec![end.clone()]), (AUTO, vec![])] {
                let hub = FakeHub::default();
                hub.replies.lock().unwrap().extend(error.clone().map(Err));
                let r = rig(name, queued(), Duration::ZERO, hub);
                r.send(command.clone());
                let (notices, ..) = r.finish();
                assert_eq!(manual_ends(&notices), expected, "{name} {command:?}");
            }
        }
    }

    #[test]
    fn manual_done_closes_an_interrupted_wait() {
        let r = rig("done-interrupted", queued(), WIFI_WAIT, offline_hub());
        // Older than the wait: it ends as interrupted.
        let at = Instant::now();
        r.send(MANUAL);
        r.send(Command::Expire { at });
        let (notices, state, ..) = r.finish();
        assert_eq!(manual_ends(&notices), [StatusLine::Interrupted(1)]);
        // Recorded as a known result, so older builds still read the state file.
        assert_eq!(state.last_sync.map(|o| o.result), Some(SyncResult::Offline));
    }

    #[test]
    fn manual_done_closes_a_wait_followed_by_no_network() {
        let r = rig("done-second", queued(), WIFI_WAIT, offline_hub_n(2));
        r.send(MANUAL);
        r.send(NET_UP);
        let (notices, ..) = r.finish();
        assert_eq!(manual_ends(&notices), [StatusLine::Unreachable]);
    }

    #[test]
    fn manual_done_comes_after_applied_and_before_the_update_check() {
        let r = rig("done-order", reading(), WIFI_WAIT, FakeHub::default());
        r.send(MANUAL);
        let (notices, ..) = r.finish();
        let at = |f: fn(&Notice) -> bool| notices.iter().position(f).expect("notice");
        let done = at(|n| matches!(n, Notice::ManualDone(_)));
        assert!(
            at(|n| matches!(n, Notice::Applied(..))) < done,
            "{notices:?}"
        );
        assert!(done < at(|n| matches!(n, Notice::Update(_))), "{notices:?}");
    }

    /// After the state file is lost, the files already in the library are kept.
    #[test]
    fn files_on_disk_are_not_downloaded_again_without_state() {
        let hub = FakeHub::default();
        let r = rig("lost-state", ClientState::default(), WIFI_WAIT, hub);
        fs::write(r.dir.join("d1-v1.epub"), "kept").unwrap();
        fs::write(r.dir.join("d2-v2.epub"), "kept").unwrap();
        r.send(AUTO);
        let (notices, _, _, dir) = r.finish();
        assert_eq!(fs::read_to_string(dir.join("d1-v1.epub")).unwrap(), "kept");
        assert_eq!(fs::read_to_string(dir.join("d2-v2.epub")).unwrap(), "kept");
        assert_eq!(
            statuses(&notices),
            vec![StatusLine::Syncing(None), synced()]
        );
    }

    #[test]
    fn open_document_is_not_downloaded() {
        let r = rig(
            "open",
            ClientState::default(),
            WIFI_WAIT,
            FakeHub::default(),
        );
        r.open.lock().unwrap().book = Some("d2".into());
        r.send(AUTO);
        let (notices, _, _, dir) = r.finish();
        assert!(dir.join("d1-v1.epub").exists());
        assert!(!dir.join("d2-v2.epub").exists());
        assert_eq!(statuses(&notices).last(), Some(&synced()));
    }

    /// Shows the elapsed time from the start, refreshed every 10 ms.
    fn ticking() -> Timing {
        Timing {
            show_after: Duration::ZERO,
            tick: Duration::from_millis(10),
            ..Timing::default()
        }
    }

    #[test]
    fn quick_sync_shows_no_elapsed() {
        let r = rig_timing(
            "quick",
            ClientState::default(),
            FakeHub::default(),
            Timing::default(),
        );
        r.send(AUTO);
        let (notices, ..) = r.finish();
        assert_eq!(
            statuses(&notices),
            vec![
                StatusLine::Syncing(None),
                downloading(0, 2),
                downloading(2, 2),
                synced()
            ]
        );
    }

    #[test]
    fn long_request_shows_elapsed() {
        let (hub, entered, release) = gated();
        let r = rig_timing("long", ClientState::default(), hub, ticking());
        r.send(AUTO);
        entered.recv().unwrap();
        thread::sleep(Duration::from_millis(50));
        release.send(()).unwrap();
        drop(release);
        let (notices, ..) = r.finish();
        let s = statuses(&notices);
        assert!(
            s.iter().any(|s| matches!(s, StatusLine::Syncing(Some(_)))),
            "{s:?}"
        );
        assert_eq!(s.last(), Some(&synced()));
        let first_download = s
            .iter()
            .position(|s| matches!(s, StatusLine::Downloading { .. }));
        assert!(
            s[first_download.unwrap()..]
                .iter()
                .all(|s| !matches!(s, StatusLine::Syncing(Some(_)))),
            "{s:?}"
        );
    }

    #[test]
    fn wifi_wait_shows_connecting_elapsed() {
        let timing = Timing {
            wifi_wait: Duration::from_millis(50),
            ..ticking()
        };
        let r = rig_timing("connecting", queued(), offline_hub(), timing);
        r.send(AUTO);
        // The sender stays alive: only the bounded wait can end the pass.
        let mut notices = vec![];
        while notices.last()
            != Some(&Notice::WantWifi {
                on: false,
                manual: false,
            })
        {
            let n = r.notices.recv_timeout(Duration::from_secs(5));
            notices.push(n.expect("the Wi-Fi wait is bounded"));
        }
        let s = statuses(&notices);
        let connecting = s.iter().position(|s| *s == StatusLine::Connecting(None));
        assert!(
            s[connecting.expect("Connecting(None)")..]
                .iter()
                .any(|s| matches!(s, StatusLine::Connecting(Some(_)))),
            "{s:?}"
        );
        assert_eq!(s.last(), Some(&StatusLine::Paused(1)));
    }

    #[test]
    fn dropped_ticker_stops_publishing() {
        let (tx, rx) = mpsc::channel();
        let notify = Arc::new(move |n| {
            let _ = tx.send(n);
        });
        let ticker = Ticker::start(Instant::now(), ticking(), notify);
        rx.recv_timeout(Duration::from_secs(5)).expect("ticks");
        // What a panic unwinding through `sync` does.
        drop(ticker);
        while rx.try_recv().is_ok() {}
        // The thread is joined: the sender it held is gone.
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(50)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    fn updates(notices: &[Notice]) -> Vec<UpdateNotice> {
        notices
            .iter()
            .filter_map(|n| match n {
                Notice::Update(u) => Some(u.clone()),
                _ => None,
            })
            .collect()
    }

    fn offer(version: &str, bytes: &[u8]) -> Offer {
        let sha: String = sha2::Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Offer::new(version, bytes.len() as u64, &sha).unwrap()
    }

    const UPDATE: Command = Command::Update {
        install: None,
        may_ask_wifi: true,
    };

    /// Collects notices up to the end of a sync, so that the next command starts a pass of its own.
    fn wait_synced(r: &Rig, seen: &mut Vec<Notice>) {
        loop {
            let n = r.notices.recv_timeout(Duration::from_secs(5)).unwrap();
            let done = matches!(n, Notice::Status(StatusLine::SyncedAt(..)));
            seen.push(n);
            if done {
                return;
            }
        }
    }

    #[test]
    fn successful_syncs_check_for_updates_at_most_every_period() {
        let fw = FakeFirmware::default();
        let newer = offer("2099.1.1", b"x");
        fw.latest.lock().unwrap().push_back(Ok(Some(newer.clone())));
        let r = rig_updates(
            "update-auto",
            reading(),
            FakeHub::default(),
            fw,
            Timing::default(),
        );
        let mut notices = vec![];
        r.send(AUTO);
        wait_synced(&r, &mut notices);
        r.send(AUTO);
        wait_synced(&r, &mut notices);
        let fw = r.firmware.clone();
        notices.extend(r.finish().0);
        assert_eq!(*fw.checks.lock().unwrap(), 1);
        assert_eq!(
            updates(&notices),
            [UpdateNotice::Checked {
                offer: Some(newer),
                manual: false
            }]
        );
    }

    /// A state whose last check is `hours` old, negative for a date ahead of the clock.
    fn checked(hours: i64, release: Option<&Offer>) -> ClientState {
        ClientState {
            update_check: Some(UpdateCheck {
                at: clock::rfc3339(&(clock::now() - SignedDuration::from_hours(hours))),
                release: release.map(|o| (o.version().into(), o.size(), o.sha256().into())),
            }),
            ..reading()
        }
    }

    /// The checks made by a worker starting from `state`, the notices and the state after `cmd`.
    fn checks_after(
        name: &str,
        state: ClientState,
        cmd: Command,
    ) -> (usize, Vec<UpdateNotice>, ClientState) {
        let r = rig_updates(
            name,
            state,
            FakeHub::default(),
            FakeFirmware::default(),
            Timing::default(),
        );
        r.send(cmd);
        let fw = r.firmware.clone();
        let (notices, state, ..) = r.finish();
        let checks = *fw.checks.lock().unwrap();
        (checks, updates(&notices), state)
    }

    #[test]
    fn automatic_checks_are_a_day_apart_across_restarts() {
        assert_eq!(checks_after("update-23h", checked(23, None), AUTO).0, 0);
        let (checks, _, state) = checks_after("update-25h", checked(25, None), AUTO);
        assert_eq!(checks, 1);
        // The new date is saved.
        assert_eq!(checks_after("update-next", state, AUTO).0, 0);
    }

    #[test]
    fn a_check_dated_ahead_of_the_clock_does_not_delay_the_next() {
        assert_eq!(checks_after("update-ahead", checked(-48, None), AUTO).0, 1);
    }

    #[test]
    fn menu_check_ignores_the_saved_date() {
        assert_eq!(checks_after("update-menu", checked(0, None), UPDATE).0, 1);
    }

    #[test]
    fn an_update_found_earlier_is_announced_at_start() {
        let newer = offer("2099.1.1", b"x");
        let r = rig_updates(
            "update-recalled",
            checked(1, Some(&newer)),
            FakeHub::default(),
            FakeFirmware::default(),
            Timing::default(),
        );
        let fw = r.firmware.clone();
        let (notices, ..) = r.finish();
        assert_eq!(*fw.checks.lock().unwrap(), 0);
        assert_eq!(
            updates(&notices),
            [UpdateNotice::Checked {
                offer: Some(newer),
                manual: false
            }]
        );
    }

    #[test]
    fn a_saved_release_not_worth_offering_is_not_announced() {
        // What the running version's own release looks like once installed.
        let installed = offer("0.0.0", b"x");
        let (_, notices, _) = checks_after("update-installed", checked(1, Some(&installed)), AUTO);
        assert_eq!(notices, []);
    }

    #[test]
    fn a_saved_release_refused_since_is_not_announced() {
        let announced = |refused: &str| {
            let dir = TempDir::new(&format!("update-refused-since-{refused}"));
            let installed = dir.join("adds/reader-kobo");
            fs::create_dir_all(&installed).unwrap();
            fs::write(installed.join(".update-refused"), refused).unwrap();
            let state = checked(1, Some(&offer("2099.1.1", b"x")));
            let (ntx, notices) = mpsc::channel();
            let tx = spawn_with(
                || Arc::new(FakeHub::default()),
                || Arc::new(FakeFirmware::default()),
                Arc::new(Mutex::new(state)),
                dir.to_path_buf(),
                Dirs::beside(installed),
                Open::default(),
                Timing::default(),
                move |n| drop(ntx.send(n)),
            );
            drop(tx);
            updates(&notices.iter().collect::<Vec<_>>()).len()
        };
        assert_eq!(announced("2099.1.1"), 0);
        assert_eq!(announced("2099.1.0"), 1);
    }

    #[test]
    fn a_failed_automatic_check_is_silent_and_retried() {
        let fw = FakeFirmware::default();
        fw.latest
            .lock()
            .unwrap()
            .push_back(Err(UpdateError::Preparing));
        let r = rig_updates(
            "update-retry",
            reading(),
            FakeHub::default(),
            fw,
            Timing::default(),
        );
        r.send(AUTO);
        r.send(AUTO);
        let fw = r.firmware.clone();
        let (notices, ..) = r.finish();
        assert_eq!(*fw.checks.lock().unwrap(), 2);
        assert_eq!(
            updates(&notices),
            [UpdateNotice::Checked {
                offer: None,
                manual: false
            }]
        );
    }

    #[test]
    fn menu_check_syncs_then_checks_even_if_recent() {
        let fw = FakeFirmware::default();
        fw.latest
            .lock()
            .unwrap()
            .extend([Ok(None), Err(UpdateError::Upstream)]);
        let r = rig_updates(
            "update-manual",
            reading(),
            FakeHub::default(),
            fw,
            Timing::default(),
        );
        r.send(AUTO);
        r.send(UPDATE);
        let (notices, _, hub, _) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert_eq!(
            updates(&notices),
            [
                UpdateNotice::Checked {
                    offer: None,
                    manual: false
                },
                UpdateNotice::Failed(UpdateError::Upstream)
            ]
        );
    }

    #[test]
    fn menu_check_reports_a_failed_sync() {
        let hub = FakeHub::default();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::Unauthorized));
        let r = rig_updates(
            "update-sync-failed",
            reading(),
            hub,
            FakeFirmware::default(),
            Timing::default(),
        );
        r.send(UPDATE);
        let fw = r.firmware.clone();
        let (notices, ..) = r.finish();
        assert_eq!(*fw.checks.lock().unwrap(), 0);
        assert_eq!(
            updates(&notices),
            [UpdateNotice::Failed(UpdateError::Unauthorized)]
        );
    }

    #[test]
    fn same_older_and_refused_versions_are_not_offered() {
        let fw = FakeFirmware::default();
        fw.latest.lock().unwrap().extend([
            Ok(Some(offer("2099.1.1", b"x"))),
            Ok(Some(offer("2099.1.2", b"x"))),
        ]);
        let r = rig_updates(
            "update-refused",
            reading(),
            FakeHub::default(),
            fw,
            Timing::default(),
        );
        let installed = r.dir.join("adds/reader-kobo");
        fs::create_dir_all(&installed).unwrap();
        fs::write(installed.join(".update-refused"), "2099.1.1\n").unwrap();
        r.send(UPDATE);
        r.send(UPDATE);
        let (notices, ..) = r.finish();
        assert_eq!(
            updates(&notices),
            [
                UpdateNotice::Checked {
                    offer: None,
                    manual: true
                },
                UpdateNotice::Checked {
                    offer: Some(offer("2099.1.2", b"x")),
                    manual: true
                },
            ]
        );
    }

    #[test]
    fn install_prepares_the_new_directory_then_stops_syncing() {
        let dir = TempDir::new("update-package");
        package(&dir.join("p.zip"), &good_files(), None);
        let bytes = fs::read(dir.join("p.zip")).unwrap();
        let fw = FakeFirmware::default();
        *fw.package.lock().unwrap() = bytes.clone();
        let r = rig_updates(
            "update-install",
            reading(),
            FakeHub::default(),
            fw,
            Timing::default(),
        );
        let adds = r.dir.join("adds");
        for (rel, text) in [
            ("reader-kobo/css/reader-user.css", "mine"),
            ("reader-kobo/Settings.toml", "settings"),
            ("reader-kobo/plato", "running"),
            ("reader-kobo/plato.sh", "#! /bin/sh"),
            ("reader-kobo.prev/plato", "previous"),
            ("reader-kobo.bad/plato", "refused"),
        ] {
            fs::create_dir_all(adds.join(rel).parent().unwrap()).unwrap();
            fs::write(adds.join(rel), text).unwrap();
        }
        let mut before = tree(&adds);
        r.send(Command::Update {
            install: Some(offer("2099.1.1", &bytes)),
            may_ask_wifi: true,
        });
        // Plato restarts: until then, no sync writes.
        r.send(MANUAL);
        r.send(UPDATE);
        r.send(Command::ModeChanged { may_ask_wifi: true });
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 1);
        assert_eq!(
            updates(&notices).last(),
            Some(&UpdateNotice::Installed("2099.1.1".into()))
        );
        let s = statuses(&notices);
        assert!(s.contains(&StatusLine::UpdateDownloading(0)), "{s:?}");
        assert_eq!(s.last(), Some(&StatusLine::UpdateRestarting));
        assert_eq!(
            fs::read_to_string(adds.join("reader-kobo.new/css/reader-user.css")).unwrap(),
            "mine"
        );
        assert!(adds.join("reader-kobo.new/plato").exists());
        // For the supervisor, which copies the settings itself.
        assert_eq!(
            fs::read_to_string(adds.join("reader-kobo.new/.update")).unwrap(),
            format!(
                "version=2099.1.1\nfrom={}\nstate=pending\n",
                super::super::VERSION
            )
        );
        assert!(!adds.join("reader-kobo.new/Settings.toml").exists());
        // The previous update's leftovers and the download are gone; the running version is intact.
        let mut after = tree(&adds);
        after.retain(|(p, _)| !p.starts_with("reader-kobo.new/"));
        before.retain(|(p, _)| p.starts_with("reader-kobo/"));
        assert_eq!(after, before);
    }

    /// Every file under `dir`, by relative path, with its content.
    fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = walkdir::WalkDir::new(dir)
            .into_iter()
            .map(Result::unwrap)
            .filter(|e| e.file_type().is_file())
            .map(|e| {
                let rel = e
                    .path()
                    .strip_prefix(dir)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_string();
                (rel, fs::read(e.path()).unwrap())
            })
            .collect();
        files.sort();
        files
    }

    #[test]
    fn a_package_refused_after_download_leaves_nothing() {
        let fw = FakeFirmware::default();
        *fw.package.lock().unwrap() = b"not a zip".to_vec();
        let r = rig_updates(
            "update-not-zip",
            reading(),
            FakeHub::default(),
            fw,
            Timing::default(),
        );
        installation(&r);
        r.send(Command::Update {
            install: Some(offer("2099.1.1", b"not a zip")),
            may_ask_wifi: true,
        });
        let (notices, _, _, dir) = r.finish();
        assert_eq!(
            updates(&notices).last(),
            Some(&UpdateNotice::Failed(UpdateError::Corrupt))
        );
        assert!(!dir.join("adds/reader-kobo.update").exists());
        assert!(!dir.join("adds/reader-kobo.new").exists());
    }

    /// An installed reader-kobo, as `Dirs::prepare` expects it.
    fn installation(r: &Rig) {
        fs::create_dir_all(r.dir.join("adds/reader-kobo")).unwrap();
        fs::write(r.dir.join("adds/reader-kobo/plato.sh"), "#! /bin/sh").unwrap();
    }

    #[test]
    fn an_installation_holds_wifi_when_the_sync_did_not_ask() {
        let r = rig_updates(
            "update-wifi",
            reading(),
            FakeHub::default(),
            FakeFirmware::default(),
            Timing::default(),
        );
        installation(&r);
        r.send(Command::Update {
            install: Some(offer("2099.1.1", b"x")),
            may_ask_wifi: true,
        });
        let (notices, ..) = r.finish();
        let wifi: Vec<_> = notices
            .iter()
            .filter(|n| matches!(n, Notice::WantWifi { .. }))
            .collect();
        assert_eq!(
            wifi,
            [
                &Notice::WantWifi {
                    on: true,
                    manual: true
                },
                &Notice::WantWifi {
                    on: false,
                    manual: true
                }
            ]
        );
    }

    #[test]
    fn a_download_that_differs_from_the_offer_is_corrupt() {
        let fw = FakeFirmware::default();
        *fw.package.lock().unwrap() = b"tampered".to_vec();
        let r = rig_updates(
            "update-corrupt",
            reading(),
            FakeHub::default(),
            fw,
            Timing::default(),
        );
        installation(&r);
        r.send(Command::Update {
            install: Some(offer("2099.1.1", b"original")),
            may_ask_wifi: true,
        });
        let (notices, _, _, dir) = r.finish();
        assert_eq!(
            updates(&notices).last(),
            Some(&UpdateNotice::Failed(UpdateError::Corrupt))
        );
        assert_eq!(
            statuses(&notices).last(),
            Some(&StatusLine::UpdateFailed(UpdateError::Corrupt))
        );
        assert!(dir.join("adds/reader-kobo.update").exists());
        assert!(!dir.join("adds/reader-kobo.update/package.zip").exists());
    }

    fn sleep(seq: u32) -> Command {
        Command::Sleep {
            seq,
            may_ask_wifi: true,
        }
    }

    fn sleep_ends(notices: &[Notice]) -> Vec<u32> {
        notices
            .iter()
            .filter_map(|n| match n {
                Notice::SleepDone(seq, _) => Some(*seq),
                _ => None,
            })
            .collect()
    }

    /// Collects notices up to the end of a sleep sync.
    fn wait_slept(r: &Rig, seen: &mut Vec<Notice>) {
        loop {
            let n = r
                .notices
                .recv_timeout(Duration::from_secs(5))
                .expect("SleepDone");
            let done = matches!(n, Notice::SleepDone(..));
            seen.push(n);
            if done {
                return;
            }
        }
    }

    fn fetched(hub: &FakeHub) -> usize {
        hub.fetched.lock().unwrap().len()
    }

    /// Waits for the request a `gated` hub holds.
    fn wait_request(entered: &Receiver<()>) {
        entered
            .recv_timeout(Duration::from_secs(5))
            .expect("a request");
    }

    #[test]
    fn sleep_sync_skips_downloads_and_updates() {
        let mut moved = server_state(1, "read", 0.0, 4, "other");
        moved.position = pos(0.5);
        let reply = manifest(vec![
            doc("d", moved),
            doc("e", server_state(1, "unread", 0.0, 0, "")),
        ]);
        let r = rig_holding_d(
            "sleep-light",
            reading(),
            FakeHub::default(),
            &[reply.clone(), reply],
        );
        let mut notices = vec![];
        r.send(sleep(1));
        wait_slept(&r, &mut notices);
        assert_eq!(fetched(&r.hub), 0);
        let missing = |n: &Notice| matches!(n, Notice::Status(StatusLine::SyncedAt(_, 1)));
        assert!(notices.iter().any(missing), "{notices:?}");
        assert_eq!(*r.firmware.checks.lock().unwrap(), 0);
        let plan = plans(&notices).remove(0);
        assert_eq!(plan.apply_status, vec![("d".into(), LocalStatus::Finished)]);
        assert!(plan
            .apply_position
            .iter()
            .any(|(id, at, _)| id == "d" && *at == offset_of(&pos(0.5))));

        r.send(AUTO);
        let fw = r.firmware.clone();
        let (_, _, hub, _dir) = r.finish();
        assert_eq!(fetched(&hub), 1);
        assert_eq!(*fw.checks.lock().unwrap(), 1);
    }

    #[test]
    fn sleep_sync_proposes() {
        let r = rig_holding_d(
            "sleep-propose",
            reading(),
            FakeHub::default(),
            &[moved_elsewhere(pos(0.5))],
        );
        open_d(&r);
        r.send(sleep(1));
        let (notices, ..) = r.finish();
        assert!(proposed(&notices), "{notices:?}");
    }

    #[test]
    fn sleep_merged_with_a_full_sync_is_full() {
        for (name, pair) in [
            ("sleep-then-full", [sleep(1), AUTO]),
            ("full-then-sleep", [AUTO, sleep(1)]),
        ] {
            let (hub, entered, release) = gated();
            // The running pass downloads nothing: what is fetched is the merged one's.
            hub.replies
                .lock()
                .unwrap()
                .push_back(Err(HubError::Unreachable));
            let r = rig(name, ClientState::default(), WIFI_WAIT, hub);
            r.send(AUTO);
            wait_request(&entered);
            for c in pair {
                r.send(c);
            }
            drop(release);
            let (notices, _, hub, _dir) = r.finish();
            assert_eq!(hub.sent.lock().unwrap().len(), 2, "{name}");
            assert_eq!(fetched(&hub), 2, "{name}");
            assert_eq!(sleep_ends(&notices), [1], "{name}");
            assert!(
                matches!(notices.last(), Some(Notice::SleepDone(1, _))),
                "{name}"
            );
        }
    }

    #[test]
    fn sleep_joins_a_running_wifi_wait() {
        let r = rig("sleep-joins", queued(), WIFI_WAIT, offline_hub());
        r.send(AUTO);
        wait_for(&r, StatusLine::Connecting(None));
        r.send(sleep(1));
        r.send(NET_UP);
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert_eq!(fetched(&hub), 2);
        assert_eq!(sleep_ends(&notices), [1]);
        assert!(
            matches!(
                notices[notices.len() - 2..],
                [
                    Notice::WantWifi {
                        on: false,
                        manual: false
                    },
                    Notice::SleepDone(1, _)
                ]
            ),
            "{notices:?}"
        );
    }

    const MODE_ON: Command = Command::ModeChanged { may_ask_wifi: true };

    #[test]
    fn full_sync_during_a_sleep_wifi_wait_downloads() {
        for (name, full) in [
            ("wait-auto", AUTO),
            ("wait-manual", MANUAL),
            ("wait-update", UPDATE),
            ("wait-mode", MODE_ON),
        ] {
            let r = rig(name, queued(), WIFI_WAIT, offline_hub());
            r.send(sleep(1));
            wait_for(&r, StatusLine::Connecting(None));
            r.send(full);
            r.send(NET_UP);
            let (notices, _, hub, _dir) = r.finish();
            assert_eq!(fetched(&hub), 2, "{name}");
            assert_eq!(sleep_ends(&notices), [1], "{name}");
        }
    }

    #[test]
    fn sleep_done_in_every_case() {
        type Ends = fn(&StatusLine) -> bool;
        let cases: [(_, _, _, Ends); 5] = [
            ("slept-ok", None, true, |s| {
                matches!(s, StatusLine::SyncedAt(..))
            }),
            (
                "slept-unreachable",
                Some(HubError::Unreachable),
                true,
                |s| *s == StatusLine::Unreachable,
            ),
            (
                "slept-unauthorized",
                Some(HubError::Unauthorized),
                true,
                |s| *s == StatusLine::Unauthorized,
            ),
            ("slept-given-up", Some(HubError::NoNetwork), true, |s| {
                *s == StatusLine::Paused(1)
            }),
            ("slept-wifi-off", Some(HubError::NoNetwork), false, |s| {
                *s == StatusLine::WifiOff(1)
            }),
        ];
        for (name, error, may_ask_wifi, ends) in cases {
            let hub = FakeHub::default();
            hub.replies.lock().unwrap().extend(error.map(Err));
            let r = rig(name, queued(), Duration::ZERO, hub);
            r.send(Command::Sleep {
                seq: 1,
                may_ask_wifi,
            });
            let (notices, ..) = r.finish();
            assert_eq!(sleep_ends(&notices), [1], "{name}");
            assert!(
                matches!(notices.last(), Some(Notice::SleepDone(1, s)) if ends(s)),
                "{name}: {notices:?}"
            );
            assert_eq!(asked_wifi(&notices), name == "slept-given-up", "{name}");
        }

        let r = rig("slept-interrupted", queued(), WIFI_WAIT, offline_hub());
        let at = Instant::now();
        r.send(sleep(1));
        r.send(Command::Expire { at });
        let (notices, ..) = r.finish();
        assert_eq!(
            notices.last(),
            Some(&Notice::SleepDone(1, StatusLine::Interrupted(1)))
        );

        let r = paused("slept-paused");
        r.send(sleep(1));
        let mut notices = vec![];
        wait_slept(&r, &mut notices);
        assert_eq!(
            notices.last(),
            Some(&Notice::SleepDone(1, StatusLine::Paused(1)))
        );
        let (rest, _, hub, _dir) = r.finish();
        assert!(rest.is_empty());
        assert_eq!(hub.sent.lock().unwrap().len(), 1);

        let dir = TempDir::new("slept-package");
        package(&dir.join("p.zip"), &good_files(), None);
        let bytes = fs::read(dir.join("p.zip")).unwrap();
        let fw = FakeFirmware::default();
        *fw.package.lock().unwrap() = bytes.clone();
        let r = rig_updates(
            "slept-restarting",
            reading(),
            FakeHub::default(),
            fw,
            Timing::default(),
        );
        installation(&r);
        r.send(Command::Update {
            install: Some(offer("2099.1.1", &bytes)),
            may_ask_wifi: true,
        });
        r.send(sleep(1));
        let (notices, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 1);
        assert!(updates(&notices).contains(&UpdateNotice::Installed("2099.1.1".into())));
        assert_eq!(
            notices.last(),
            Some(&Notice::SleepDone(1, StatusLine::UpdateRestarting))
        );
    }

    /// The end of a sleep sync that waited for Wi-Fi.
    fn assert_ends_after_the_wifi(notices: &[Notice]) {
        assert!(
            matches!(
                notices[notices.len() - 2..],
                [
                    Notice::WantWifi {
                        on: false,
                        manual: false
                    },
                    Notice::SleepDone(1, _)
                ]
            ),
            "{notices:?}"
        );
        assert_eq!(sleep_ends(notices), [1]);
    }

    #[test]
    fn expire_during_the_wait_pauses() {
        let r = rig("expire-wait", queued(), WIFI_WAIT, offline_hub());
        r.send(sleep(1));
        wait_for(&r, StatusLine::Connecting(None));
        r.send(Command::Expire { at: Instant::now() });
        let mut notices = vec![];
        wait_slept(&r, &mut notices);
        assert!(
            statuses(&notices).contains(&StatusLine::Paused(1)),
            "{notices:?}"
        );
        assert_ends_after_the_wifi(&notices);
        r.send(AUTO);
        wait_for(&r, StatusLine::Paused(1));
        assert_eq!(sent(&r), 1);
        assert_eq!(sleep_ends(&r.finish().0), [0; 0]);
    }

    #[test]
    fn expire_before_the_wait_does_not_pause() {
        let (hub, entered, release) = gated();
        hub.replies
            .lock()
            .unwrap()
            .push_back(Err(HubError::NoNetwork));
        let r = rig("expire-request", queued(), WIFI_WAIT, hub);
        r.send(sleep(1));
        wait_request(&entered);
        r.send(Command::Expire { at: Instant::now() });
        drop(release);
        let mut notices = vec![];
        wait_slept(&r, &mut notices);
        assert!(
            statuses(&notices).contains(&StatusLine::Interrupted(1)),
            "{notices:?}"
        );
        assert_ends_after_the_wifi(&notices);
        r.send(AUTO);
        let (rest, _, hub, _dir) = r.finish();
        assert_eq!(hub.sent.lock().unwrap().len(), 2);
        assert_eq!(statuses(&rest).last(), Some(&synced()));
        assert_eq!(sleep_ends(&rest), [0; 0]);
    }

    /// An automatic sync whose request is held while `queued_meanwhile` are sent, then ends with
    /// `first`; the next request finds no network.
    /// The receiver is the gate's: the hub needs it as long as it serves requests.
    fn behind_a_request(
        name: &str,
        first: Result<Reply, HubError>,
        queued_meanwhile: &[Command],
    ) -> (Rig, Receiver<()>) {
        let (hub, entered, release) = gated();
        hub.replies
            .lock()
            .unwrap()
            .extend([first, Err(HubError::NoNetwork)]);
        let r = rig(name, queued(), WIFI_WAIT, hub);
        r.send(AUTO);
        wait_request(&entered);
        for c in queued_meanwhile {
            r.send(c.clone());
        }
        drop(release);
        (r, entered)
    }

    #[test]
    fn a_sleep_sync_expired_in_the_queue_does_not_wait_for_wifi() {
        let expire = Command::Expire { at: Instant::now() };
        let mode_off = Command::ModeChanged {
            may_ask_wifi: false,
        };
        let cases = [
            (
                "expired-unreachable",
                Err(HubError::Unreachable),
                vec![sleep(1), expire.clone()],
            ),
            ("expired-ok", Ok(fixture()), vec![sleep(1), expire.clone()]),
            // Switching Wi-Fi off gives the sleep sync no new time.
            (
                "expired-mode-off",
                Ok(fixture()),
                vec![sleep(1), expire, mode_off],
            ),
        ];
        for (name, first, queued_meanwhile) in cases {
            let (r, _entered) = behind_a_request(name, first, &queued_meanwhile);
            let mut notices = vec![];
            wait_slept(&r, &mut notices);
            assert!(!asked_wifi(&notices), "{name}: {notices:?}");
            assert!(
                matches!(statuses(&notices).last(), Some(StatusLine::Interrupted(_))),
                "{name}: {notices:?}"
            );
            // Not paused.
            r.send(AUTO);
            let (rest, _, hub, _dir) = r.finish();
            assert_eq!(hub.sent.lock().unwrap().len(), 3, "{name}");
            assert_eq!(sleep_ends(&rest), [0; 0], "{name}");
        }
    }

    #[test]
    fn a_sleep_sync_expired_in_the_queue_with_wifi_off_says_so() {
        let off = Command::Sleep {
            seq: 1,
            may_ask_wifi: false,
        };
        let (r, _entered) = behind_a_request(
            "expired-wifi-off",
            Ok(fixture()),
            &[off, Command::Expire { at: Instant::now() }],
        );
        let mut notices = vec![];
        wait_slept(&r, &mut notices);
        assert!(!asked_wifi(&notices), "{notices:?}");
        assert!(
            matches!(statuses(&notices).last(), Some(StatusLine::WifiOff(_))),
            "{notices:?}"
        );
    }

    #[test]
    fn a_request_after_the_expiry_waits_for_wifi() {
        let expire = Command::Expire { at: Instant::now() };
        let cases = [("renewed-sync", AUTO, 1), ("renewed-sleep", sleep(2), 2)];
        for (name, after, seq) in cases {
            let (r, _entered) =
                behind_a_request(name, Ok(fixture()), &[sleep(1), expire.clone(), after]);
            wait_for(&r, StatusLine::Connecting(None));
            r.send(NET_UP);
            let (notices, ..) = r.finish();
            assert_eq!(sleep_ends(&notices), [seq], "{name}");
        }
    }

    #[test]
    fn sleep_done_carries_the_latest_seq() {
        let (hub, entered, release) = gated();
        let r = rig("seq-queued", ClientState::default(), WIFI_WAIT, hub);
        r.send(AUTO);
        wait_request(&entered);
        r.send(sleep(1));
        r.send(sleep(2));
        drop(release);
        let (notices, ..) = r.finish();
        assert_eq!(sleep_ends(&notices), [2]);

        let r = rig("seq-wait", queued(), WIFI_WAIT, offline_hub());
        r.send(sleep(1));
        wait_for(&r, StatusLine::Connecting(None));
        r.send(sleep(2));
        r.send(NET_UP);
        let (notices, ..) = r.finish();
        assert_eq!(sleep_ends(&notices), [2]);
    }
}
