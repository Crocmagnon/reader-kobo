//! Going to sleep and waking up, shared by the device and the emulator. Each binary keeps its
//! part: deciding when to sleep and wake, suspending, and carrying out the Wi-Fi actions.

use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use crate::context::Context;
use crate::framebuffer::UpdateMode;
use crate::helpers::save_toml;
use crate::reader_hub::ui as reader_hub;
use crate::settings::{IntermKind, SETTINGS_PATH};
use crate::view::{Bus, Event, Hub, RenderData, RenderQueue, View};
use crate::view::common::locate;
use crate::view::intermission::Intermission;
use crate::wifi::Action;

pub const SUSPEND_WAIT_DELAY: Duration = Duration::from_secs(15);
const PREPARE_SUSPEND_WAIT_DELAY: Duration = Duration::from_secs(3);

/// How far asleep: `Preparing` until `PrepareSuspend`, then `Suspending` until the wake-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Preparing,
    Suspending,
}

#[derive(Default)]
pub struct Sleep {
    /// Dropping the receiver cancels the stage's timer.
    current: Option<(Stage, Receiver<()>)>,
}

impl Sleep {
    /// `None`: awake.
    pub fn stage(&self) -> Option<Stage> {
        self.current.as_ref().map(|current| current.0)
    }

    /// Shows the sleep screen; `PrepareSuspend` follows.
    pub fn fall_asleep(&mut self, view: &mut dyn View, hub: &Hub, bus: &mut Bus, rq: &mut RenderQueue, context: &mut Context) {
        view.handle_event(&Event::Suspend, hub, bus, rq, context);
        let interm = Intermission::new(context.fb.rect(), IntermKind::Suspend, context);
        rq.add(RenderData::new(interm.id(), *interm.rect(), UpdateMode::Full));
        self.enter(Stage::Preparing, PREPARE_SUSPEND_WAIT_DELAY, hub);
        view.children_mut().push(Box::new(interm) as Box<dyn View>);
    }

    /// On `PrepareSuspend`: records everything, turns the light off and returns the Wi-Fi
    /// action; `Suspend` follows. Does nothing outside `Preparing`: the timer may have sent the
    /// event just before a wake-up.
    pub fn prepare(&mut self, hub: &Hub, context: &mut Context) -> Option<Action> {
        if self.stage() != Some(Stage::Preparing) {
            return None;
        }
        let path = Path::new(SETTINGS_PATH);
        save_toml(&context.settings, path).map_err(|e| eprintln!("Can't save settings: {:#}.", e)).ok();
        reader_hub::suspending(context);
        context.library.flush();

        if context.settings.frontlight {
            context.settings.frontlight_levels = context.frontlight.levels();
            context.frontlight.set_intensity(0.0);
            context.frontlight.set_warmth(0.0);
        }
        let action = context.wifi.suspend();
        // https://github.com/koreader/koreader/commit/71afe36
        self.enter(Stage::Suspending, SUSPEND_WAIT_DELAY, hub);
        action
    }

    /// Sends `Suspend` again later: the device couldn't sleep, or woke up by itself.
    pub fn retry_suspend(&mut self, hub: &Hub) {
        self.enter(Stage::Suspending, SUSPEND_WAIT_DELAY, hub);
    }

    /// Removes the sleep screen and returns the Wi-Fi action to carry out, after turning the
    /// light back on.
    pub fn wake(&mut self, view: &mut dyn View, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) -> Option<Action> {
        let mut action = None;
        if self.current.take()?.0 == Stage::Suspending {
            if context.settings.frontlight {
                let levels = context.settings.frontlight_levels;
                context.frontlight.set_warmth(levels.warmth);
                context.frontlight.set_intensity(levels.intensity);
            }
            action = context.wifi.resume(Instant::now());
        }
        if let Some(index) = locate::<Intermission>(view) {
            let rect = *view.child(index).rect();
            view.children_mut().remove(index);
            rq.add(RenderData::expose(rect, UpdateMode::Full));
        }
        hub.send(Event::ClockTick).ok();
        hub.send(Event::BatteryTick).ok();
        action
    }

    fn enter(&mut self, stage: Stage, delay: Duration, hub: &Hub) {
        let (tx, rx) = mpsc::channel();
        let hub = hub.clone();
        self.current = Some((stage, rx));
        thread::spawn(move || {
            thread::sleep(delay);
            if tx.send(()).is_ok() {
                let event = match stage {
                    Stage::Preparing => Event::PrepareSuspend,
                    Stage::Suspending => Event::Suspend,
                };
                hub.send(event).ok();
            }
        });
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
        assert!(events.recv_timeout(LONG).is_err(), "the replaced stage's timer fired");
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
    fn an_event_sent_just_before_a_wake_up_finds_no_stage() {
        let (hub, events) = mpsc::channel();
        let mut sleep = Sleep::default();
        sleep.enter(Stage::Preparing, DELAY, &hub);
        assert!(matches!(events.recv_timeout(LONG), Ok(Event::PrepareSuspend)));
        // Still awaited until the wake-up.
        assert_eq!(sleep.stage(), Some(Stage::Preparing));
        sleep = Sleep::default();
        assert_ne!(sleep.stage(), Some(Stage::Preparing));
    }
}
