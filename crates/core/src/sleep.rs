//! Going to sleep and waking up. The main loop decides when; suspending and carrying out the Wi-Fi
//! actions are left to its `Platform`, the Kobo or the emulator.

use crate::context::Context;
use crate::framebuffer::UpdateMode;
use crate::helpers::save_toml;
use crate::input::DeviceEvent;
use crate::reader_hub::ui as reader_hub;
use crate::reader_hub::worker::StatusLine;
use crate::settings::{IntermKind, SETTINGS_PATH};
use crate::view::common::locate;
use crate::view::intermission::Intermission;
use crate::view::notification;
use crate::view::reader::Reader;
use crate::view::{Bus, Event, Hub, RenderData, RenderQueue, View};
use crate::wifi::Action;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

/// How far asleep: `Preparing` until `PrepareSuspend`, then `Syncing` while the sleep sync of
/// that number runs, with `[reader-hub]`, then `Suspending` until the wake-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Preparing,
    Syncing(u32),
    Suspending,
}

/// The waits of the way to sleep. The default ones are the reader's; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Delays {
    /// From the sleep screen to `PrepareSuspend`.
    pub prepare: Duration,
    /// Before `Suspend`, and between two tries.
    pub retry: Duration,
    /// How long the sleep waits for its sync.
    pub sync_limit: Duration,
}

impl Default for Delays {
    fn default() -> Self {
        Delays {
            prepare: Duration::from_secs(3),
            retry: Duration::from_secs(15),
            sync_limit: Duration::from_secs(20),
        }
    }
}

/// Whom a `NetUp` reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetUp {
    Nobody,
    /// The sync worker only: the notification waits for the wake-up.
    Worker,
    /// The sync worker and the notification of the connection.
    WorkerAndNotice,
}

#[derive(Default)]
pub struct Sleep {
    delays: Delays,
    /// Dropping the receiver cancels the stage's timer.
    current: Option<(Stage, Receiver<()>)>,
    /// A `NetUp` heard under the sleep screen, not notified yet.
    held_net_up: bool,
    /// The event that opens a view, heard under the sleep screen: that view would replace the one
    /// carrying the screen. Only the last one is kept.
    held_opening: Option<Event>,
}

impl Sleep {
    /// Awake, with these waits.
    pub fn new(delays: Delays) -> Sleep {
        Sleep {
            delays,
            ..Sleep::default()
        }
    }

    /// `None`: awake.
    pub fn stage(&self) -> Option<Stage> {
        self.current.as_ref().map(|current| current.0)
    }

    /// Whether the sync numbered `seq` is the one the sleep waits for.
    fn awaits(&self, seq: u32) -> bool {
        self.stage() == Some(Stage::Syncing(seq))
    }

    /// Whether a connection made now is of use: always awake, and while a sleep sync runs or is
    /// about to.
    pub fn hears_net_up(&self, will_sync: bool) -> bool {
        match self.stage() {
            None | Some(Stage::Syncing(_)) => true,
            Some(Stage::Preparing) => will_sync,
            Some(Stage::Suspending) => false,
        }
    }

    /// Whom a `NetUp` heard now reaches; `online`: the connection was already known.
    pub fn net_up_reach(&mut self, online: bool) -> NetUp {
        // A held one is known already, and is still to be notified.
        if online && (self.stage().is_some() || !self.held_net_up) {
            return NetUp::Nobody;
        }
        self.held_net_up = self.stage().is_some();
        if self.held_net_up {
            NetUp::Worker
        } else {
            NetUp::WorkerAndNotice
        }
    }

    /// At a wake-up: sends a held `NetUp` again, unless its connection is gone.
    fn replay_net_up(&mut self, online: bool, hub: &Hub) {
        self.held_net_up &= online;
        if self.held_net_up {
            eprintln!("reader-hub: sleep: replaying NetUp");
            hub.send(Event::Device(DeviceEvent::NetUp)).ok();
        }
    }

    /// Keeps an event that opens a view, sent again at the wake-up.
    pub fn hold_opening(&mut self, event: Event) {
        eprintln!("sleep: a view waits for the wake-up to open");
        self.held_opening = Some(event);
    }

    /// Whether going to sleep has turned the light off: its levels must not be read then.
    pub fn light_is_off(&self) -> bool {
        matches!(self.stage(), Some(Stage::Syncing(_) | Stage::Suspending))
    }

    /// Shows the sleep screen; `PrepareSuspend` follows. `history`: the views under `view`.
    pub fn fall_asleep<'a>(
        &mut self,
        view: &mut dyn View,
        history: impl Iterator<Item = &'a mut Box<dyn View>>,
        hub: &Hub,
        bus: &mut Bus,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        suspend_views(view, history, hub, bus, rq, context);
        notification::dismiss(view, context);
        let interm = Intermission::new(context.fb.rect(), IntermKind::Suspend, context);
        rq.add(RenderData::new(
            interm.id(),
            *interm.rect(),
            UpdateMode::Full,
        ));
        self.enter(Stage::Preparing, self.delays.prepare, hub);
        view.children_mut().push(Box::new(interm) as Box<dyn View>);
    }

    /// On `PrepareSuspend`: records everything and turns the light off. With `[reader-hub]`,
    /// says on the sleep screen that it syncs and waits in `Syncing`; otherwise returns the Wi-Fi
    /// action, and `Suspend` follows. Does nothing outside `Preparing`: the timer may have sent
    /// the event just before a wake-up.
    pub fn prepare(
        &mut self,
        view: &mut dyn View,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> Option<Action> {
        if self.stage() != Some(Stage::Preparing) {
            return None;
        }
        let path = Path::new(SETTINGS_PATH);
        save_toml(&context.settings, path)
            .map_err(|e| eprintln!("Can't save settings: {:#}.", e))
            .ok();
        context.library.flush();

        if context.settings.frontlight {
            context.settings.frontlight_levels = context.frontlight.levels();
            context.frontlight.set_intensity(0.0);
            context.frontlight.set_warmth(0.0);
        }
        match reader_hub::suspending(context) {
            Some(seq) => {
                eprintln!(
                    "reader-hub: sleep: waiting for sync {seq}, at most {} s",
                    self.delays.sync_limit.as_secs()
                );
                show_status(view, StatusLine::Syncing(None).to_string(), rq, context);
                self.enter(Stage::Syncing(seq), self.delays.sync_limit, hub);
                None
            }
            None => self.suspend(hub, context),
        }
    }

    /// On `SleepDone`: the Wi-Fi action if the sleep was waiting for that sync, whose end is
    /// then shown.
    pub fn sync_over(
        &mut self,
        seq: u32,
        status: StatusLine,
        view: &mut dyn View,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> Option<Action> {
        if !self.awaits(seq) {
            return None;
        }
        show_status(view, status.to_string(), rq, context);
        eprintln!("reader-hub: sleep: sync {seq} over, suspending");
        self.suspend(hub, context)
    }

    /// On `SleepSyncLimit`: stops waiting for that sync, if the sleep still was.
    pub fn sync_limit(
        &mut self,
        seq: u32,
        view: &mut dyn View,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> Option<Action> {
        if !self.awaits(seq) {
            return None;
        }
        show_status(view, "Synchronisation interrompue".to_string(), rq, context);
        reader_hub::sleep_limit(context);
        eprintln!(
            "reader-hub: sleep: sync {seq} not over after {} s, suspending",
            self.delays.sync_limit.as_secs()
        );
        self.suspend(hub, context)
    }

    fn suspend(&mut self, hub: &Hub, context: &mut Context) -> Option<Action> {
        let action = context.wifi.suspend();
        // https://github.com/koreader/koreader/commit/71afe36
        self.enter(Stage::Suspending, self.delays.retry, hub);
        action
    }

    /// Sends `Suspend` again later: the device couldn't sleep, or woke up by itself.
    pub fn retry_suspend(&mut self, hub: &Hub) {
        self.enter(Stage::Suspending, self.delays.retry, hub);
    }

    /// Removes the sleep screen and returns the Wi-Fi action to carry out, after turning the
    /// light back on.
    pub fn wake(
        &mut self,
        view: &mut dyn View,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> Option<Action> {
        let mut action = None;
        let stage = self.current.take()?.0;
        if let Stage::Syncing(seq) = stage {
            eprintln!("reader-hub: sleep: woken during sync {seq}");
        }
        if stage != Stage::Preparing && context.settings.frontlight {
            let levels = context.settings.frontlight_levels;
            context.frontlight.set_warmth(levels.warmth);
            context.frontlight.set_intensity(levels.intensity);
        }
        // `Syncing` has not switched the radio off, and its sync goes on.
        if stage == Stage::Suspending {
            action = context.wifi.resume(Instant::now());
            reader_hub::waking(context);
        }
        if let Some(index) = locate::<Intermission>(view) {
            let rect = *view.child(index).rect();
            view.children_mut().remove(index);
            rq.add(RenderData::expose(rect, UpdateMode::Full));
        }
        hub.send(Event::WakeUp).ok();
        hub.send(Event::ClockTick).ok();
        hub.send(Event::BatteryTick).ok();
        self.replay_net_up(context.online, hub);
        if let Some(mut event) = self.held_opening.take() {
            // The sync may have received another position since the tap.
            if let Event::Open(info) = &mut event {
                if let Some(current) = context.library.book(&info.file.path) {
                    **info = current;
                }
            }
            hub.send(event).ok();
        }
        action
    }

    fn enter(&mut self, stage: Stage, delay: Duration, hub: &Hub) {
        let (tx, rx) = mpsc::channel();
        let hub = hub.clone();
        // A new sleep, or the radio switched off.
        if !matches!(stage, Stage::Syncing(_)) {
            self.held_net_up = false;
        }
        self.current = Some((stage, rx));
        thread::spawn(move || {
            thread::sleep(delay);
            if tx.send(()).is_ok() {
                let event = match stage {
                    Stage::Preparing => Event::PrepareSuspend,
                    Stage::Syncing(seq) => Event::SleepSyncLimit(seq),
                    Stage::Suspending => Event::Suspend,
                };
                hub.send(event).ok();
            }
        });
    }
}

/// Sends `Suspend` to `view` and to the books under it in `history`: a book under a dictionary or
/// system information screen must record its page and stop its background work too.
pub fn suspend_views<'a>(
    view: &mut dyn View,
    history: impl Iterator<Item = &'a mut Box<dyn View>>,
    hub: &Hub,
    bus: &mut Bus,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    view.handle_event(&Event::Suspend, hub, bus, rq, context);
    for under in history {
        if under.is::<Reader>() {
            under.handle_event(&Event::Suspend, hub, bus, rq, context);
        }
    }
}

fn show_status(view: &mut dyn View, text: String, rq: &mut RenderQueue, context: &mut Context) {
    let Some(index) = locate::<Intermission>(view) else {
        return;
    };
    if let Some(screen) = view.child_mut(index).downcast_mut::<Intermission>() {
        screen.show_status(text, rq, &mut context.fonts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_millis(300);

    #[test]
    fn a_stage_replaces_the_other_and_its_timer() {
        let (hub, events) = mpsc::channel();
        let mut sleep = Sleep::default();
        assert_eq!(sleep.stage(), None);
        sleep.enter(Stage::Preparing, DELAY, &hub);
        assert_eq!(sleep.stage(), Some(Stage::Preparing));
        sleep.enter(Stage::Suspending, DELAY, &hub);
        assert_eq!(sleep.stage(), Some(Stage::Suspending));
        assert!(matches!(events.recv_timeout(LONG), Ok(Event::Suspend)));
        assert!(
            events.recv_timeout(LONG).is_err(),
            "the replaced stage's timer fired"
        );
    }

    #[test]
    fn a_cancelled_timer_sends_nothing() {
        let (hub, events) = mpsc::channel();
        let mut sleep = Sleep::default();
        sleep.enter(Stage::Preparing, DELAY, &hub);
        sleep = Sleep::default();
        assert_eq!(sleep.stage(), None);
        assert!(events.recv_timeout(LONG).is_err());
    }

    #[test]
    fn the_sync_limit_carries_the_number_of_its_sync() {
        let (hub, events) = mpsc::channel();
        let mut sleep = Sleep::default();
        sleep.enter(Stage::Syncing(7), DELAY, &hub);
        assert!(matches!(
            events.recv_timeout(LONG),
            Ok(Event::SleepSyncLimit(7))
        ));
    }

    #[test]
    fn only_the_awaited_sync_ends_the_wait() {
        let (hub, _events) = mpsc::channel();
        let mut sleep = Sleep::default();
        assert!(!sleep.awaits(1), "awake");
        sleep.enter(Stage::Preparing, LONG, &hub);
        assert!(!sleep.awaits(1), "slept again, the new sync not started");
        sleep.enter(Stage::Syncing(2), LONG, &hub);
        assert!(!sleep.awaits(1), "the sync of an earlier sleep");
        assert!(sleep.awaits(2));
        sleep.enter(Stage::Suspending, LONG, &hub);
        assert!(!sleep.awaits(2), "over after the limit");
        sleep = Sleep::default();
        assert!(!sleep.awaits(2), "woken up");
    }

    fn replayed(events: &mpsc::Receiver<Event>) -> bool {
        matches!(events.try_recv(), Ok(Event::Device(DeviceEvent::NetUp)))
    }

    #[test]
    fn a_net_up_heard_under_the_sleep_screen_is_notified_at_wake_up() {
        for stages in [
            &[Stage::Preparing][..],
            &[Stage::Syncing(1)],
            &[Stage::Preparing, Stage::Syncing(1)],
        ] {
            let (hub, events) = mpsc::channel();
            let mut sleep = Sleep::default();
            sleep.enter(stages[0], LONG, &hub);
            assert_eq!(sleep.net_up_reach(false), NetUp::Worker, "{stages:?}");
            assert_eq!(
                sleep.net_up_reach(true),
                NetUp::Nobody,
                "both udhcpc and the poll report it"
            );
            for &stage in &stages[1..] {
                sleep.enter(stage, LONG, &hub);
            }
            sleep.current = None; // woken up
            sleep.replay_net_up(true, &hub);
            assert!(replayed(&events), "{stages:?}");
            // The replay finds the connection known, and is notified all the same, once.
            assert_eq!(
                sleep.net_up_reach(true),
                NetUp::WorkerAndNotice,
                "{stages:?}"
            );
            assert_eq!(sleep.net_up_reach(true), NetUp::Nobody, "{stages:?}");
        }
    }

    #[test]
    fn a_held_net_up_does_not_outlive_its_connection_or_its_sleep() {
        let (hub, events) = mpsc::channel();
        let mut sleep = Sleep::default();
        assert_eq!(sleep.net_up_reach(false), NetUp::WorkerAndNotice, "awake");
        assert_eq!(sleep.net_up_reach(true), NetUp::Nobody, "awake, known");
        for (stage, what) in [
            (Stage::Suspending, "the radio is cut"),
            (Stage::Preparing, "another sleep"),
        ] {
            sleep.enter(Stage::Syncing(1), LONG, &hub);
            assert_eq!(sleep.net_up_reach(false), NetUp::Worker);
            sleep.enter(stage, LONG, &hub);
            sleep.current = None;
            sleep.replay_net_up(true, &hub);
            assert!(!replayed(&events), "{what}");
            assert_eq!(sleep.net_up_reach(true), NetUp::Nobody, "{what}");
        }
        sleep.enter(Stage::Syncing(2), LONG, &hub);
        assert_eq!(sleep.net_up_reach(false), NetUp::Worker);
        sleep.current = None;
        sleep.replay_net_up(false, &hub);
        assert!(
            !replayed(&events),
            "the connection was lost before the wake-up"
        );
        assert_eq!(sleep.net_up_reach(true), NetUp::Nobody);
    }

    #[test]
    fn the_light_is_off_from_the_sync_to_the_wake_up() {
        let (hub, _events) = mpsc::channel();
        let mut sleep = Sleep::default();
        assert!(!sleep.light_is_off(), "awake");
        for (stage, off) in [
            (Stage::Preparing, false),
            (Stage::Syncing(1), true),
            (Stage::Suspending, true),
        ] {
            sleep.enter(stage, LONG, &hub);
            assert_eq!(sleep.light_is_off(), off, "{stage:?}");
        }
    }

    #[test]
    fn net_up_is_heard_while_a_sync_may_use_it() {
        let (hub, _events) = mpsc::channel();
        let mut sleep = Sleep::default();
        let heard = |sleep: &Sleep| (sleep.hears_net_up(true), sleep.hears_net_up(false));
        assert_eq!(heard(&sleep), (true, true));
        sleep.enter(Stage::Preparing, LONG, &hub);
        assert_eq!(heard(&sleep), (true, false));
        sleep.enter(Stage::Syncing(1), LONG, &hub);
        assert_eq!(heard(&sleep), (true, true));
        sleep.enter(Stage::Suspending, LONG, &hub);
        assert_eq!(heard(&sleep), (false, false));
    }
}
