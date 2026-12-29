use std::sync::mpsc::{Receiver, Sender};
use plato_core::anyhow::Error;
use plato_core::context::Context;
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::battery::Battery;
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::framebuffer::Framebuffer;
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::frontlight::{Frontlight, LightLevels};
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::input::InputEvent;
use plato_core::lightsensor::LightSensor;
use plato_core::rtc::Rtc;
use plato_core::sleep::{Delays, Stage};
use plato_core::ssh::Ssh;
use plato_core::view::{Event, View};
use plato_core::wifi::{Action, Radio};

/// What the main loop asks of the hardware.
pub trait Platform {
    #[cfg(not(all(target_arch = "arm", target_env = "musl")))]
    fn framebuffer(&mut self) -> Result<Box<dyn Framebuffer>, Error>;
    #[cfg(not(all(target_arch = "arm", target_env = "musl")))]
    fn battery(&mut self) -> Result<Box<dyn Battery>, Error>;
    #[cfg(not(all(target_arch = "arm", target_env = "musl")))]
    fn frontlight(&mut self, levels: LightLevels) -> Result<Box<dyn Frontlight>, Error>;
    /// Starts the touch screen, the buttons and USB, which arrive on `hub`. Returns the queue of
    /// raw events, if there is one.
    #[cfg(not(all(target_arch = "arm", target_env = "musl")))]
    fn start_inputs(&mut self, context: &Context, hub: &Sender<Event>) -> Option<Sender<InputEvent>>;

    /// `None`: the machine has no ssh server.
    fn ssh(&mut self) -> Option<Box<dyn Ssh>>;
    fn rtc(&mut self) -> Option<Rtc>;
    fn light_sensor(&mut self) -> Result<Box<dyn LightSensor>, Error>;
    /// The next event; `None` if the queue is closed.
    fn next_event(&mut self, events: &Receiver<Event>, view: &dyn View, stage: Option<Stage>,
                  context: &mut Context) -> Option<Event>;
    fn apply_wifi(&mut self, action: Action, hub: &Sender<Event>);
    fn wait_for_wifi(&mut self);
    /// `None`: nothing to read, or not reliable yet.
    fn read_radio(&self) -> Option<Radio>;
    fn log_signal(&self);
    fn essid(&self) -> String;
    /// How long the loop waits on the way to sleep.
    fn sleep_delays(&self) -> Delays {
        Delays::default()
    }
    /// Returns on wake-up.
    fn suspend(&mut self);
    /// Brings the hardware back after `suspend`.
    fn resume(&mut self);
}
