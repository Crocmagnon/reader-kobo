use crate::canvas::FBCanvas;
use crate::control;
use plato_app::platform::Platform;
use plato_core::anyhow::Error;
use plato_core::battery::{Battery, FakeBattery};
use plato_core::context::Context;
use plato_core::device::CURRENT_DEVICE;
use plato_core::framebuffer::Framebuffer;
use plato_core::frontlight::{Frontlight, LightLevels};
use plato_core::geom::Axis;
use plato_core::gesture::{gesture_events, GestureEvent};
use plato_core::input::{ButtonCode, ButtonStatus, DeviceEvent, FingerStatus, InputEvent};
use plato_core::pt;
use plato_core::rtc::Rtc;
use plato_core::sleep::{Delays, Stage};
use plato_core::ssh::{self, Ssh};
use plato_core::view::{EntryId, Event, View};
use plato_core::wifi::{Action, Radio};
use sdl2::event::Event as SdlEvent;
use sdl2::keyboard::{Keycode, Mod, Scancode};
use sdl2::mouse::MouseState;
use sdl2::render::BlendMode;
use sdl2::{EventPump, VideoSubsystem};
use std::env;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

/// An ssh server that only remembers whether it was turned on.
#[derive(Default)]
struct FakeSsh(AtomicBool);

impl Ssh for FakeSsh {
    fn status(&self) -> ssh::Status {
        let on = self.0.load(Ordering::SeqCst);
        ssh::Status {
            running: on,
            enabled: on,
            address: Some("192.0.2.1".to_string()),
            keys: 2,
        }
    }

    fn set(&self, on: bool, hub: &Sender<Event>) {
        self.0.store(on, Ordering::SeqCst);
        hub.send(Event::Notify(format!(
            "SSH {}",
            if on { "activé" } else { "désactivé" }
        )))
        .ok();
    }

    fn repair(&self, _hub: &Sender<Event>) {}
}

/// The Kobo's main loop in an SDL window, driven by the keyboard, the mouse and `tools/emu`.
/// The radio, the sleep and the ssh server are simulated.
pub struct EmulatorPlatform {
    video: VideoSubsystem,
    event_pump: EventPump,
    /// Set by `start_inputs`.
    hub: Option<Sender<Event>>,
    inputs: Option<Sender<DeviceEvent>>,
    queries: Option<Receiver<control::Request>>,
    /// `netup hold`: the simulated connection is not reported.
    netup_held: bool,
    /// `suspend` was asked for: there is no hardware to suspend.
    asleep: bool,
}

impl EmulatorPlatform {
    pub fn new() -> EmulatorPlatform {
        let sdl = sdl2::init().unwrap();
        let video = sdl.video().unwrap();
        let event_pump = sdl.event_pump().unwrap();
        EmulatorPlatform {
            video,
            event_pump,
            hub: None,
            inputs: None,
            queries: None,
            netup_held: false,
            asleep: false,
        }
    }

    fn answer_queries(&mut self, view: &dyn View, stage: Option<Stage>, context: &mut Context) {
        let Some(queries) = self.queries.as_ref() else {
            return;
        };
        while let Ok((query, reply)) = queries.try_recv() {
            let answer = match query {
                control::Query::NetUp { hold } => {
                    self.netup_held = hold;
                    if !hold {
                        if let Some(hub) = &self.hub {
                            hub.send(Event::Device(DeviceEvent::NetUp)).ok();
                        }
                    }
                    Ok(String::new())
                }
                query => {
                    let sleeping = match stage {
                        _ if self.asleep => Some("asleep"),
                        Some(Stage::Preparing) => Some("preparing"),
                        Some(Stage::Syncing(_)) => Some("syncing"),
                        Some(Stage::Suspending) => Some("suspending"),
                        None => None,
                    };
                    control::answer(query, view, sleeping, context)
                }
            };
            reply.send(answer).ok();
        }
    }

    fn read_window(&mut self, rotation: i8) {
        let (Some(hub), Some(inputs)) = (&self.hub, &self.inputs) else {
            return;
        };
        while let Some(sdl_evt) = self.event_pump.poll_event() {
            match sdl_evt {
                // SDL also turns SIGINT and SIGTERM into `Quit`.
                SdlEvent::Quit { .. }
                | SdlEvent::KeyDown {
                    keycode: Some(Keycode::Escape),
                    keymod: Mod::NOMOD,
                    ..
                } => {
                    hub.send(Event::Select(EntryId::Quit)).ok();
                }
                SdlEvent::KeyUp {
                    scancode: Some(scancode),
                    keymod: Mod::NOMOD,
                    timestamp,
                    ..
                } => {
                    if let Some(code) = code_from_key(scancode) {
                        inputs
                            .send(DeviceEvent::Button {
                                time: seconds(timestamp),
                                code,
                                status: ButtonStatus::Released,
                            })
                            .ok();
                    }
                }
                SdlEvent::KeyDown {
                    scancode: Some(scancode),
                    keymod: Mod::NOMOD,
                    timestamp,
                    repeat,
                    ..
                } => match scancode {
                    Scancode::LeftBracket => {
                        inputs
                            .send(DeviceEvent::RotateScreen((3 + rotation) % 4))
                            .ok();
                    }
                    Scancode::RightBracket => {
                        inputs
                            .send(DeviceEvent::RotateScreen((5 + rotation) % 4))
                            .ok();
                    }
                    Scancode::S => {
                        hub.send(Event::Select(EntryId::TakeScreenshot)).ok();
                    }
                    Scancode::I | Scancode::O => {
                        let mouse_state = MouseState::new(&self.event_pump);
                        let center = pt!(mouse_state.x(), mouse_state.y());
                        let gesture = if scancode == Scancode::I {
                            GestureEvent::Spread {
                                center,
                                factor: 2.0,
                                axis: Axis::Diagonal,
                            }
                        } else {
                            GestureEvent::Pinch {
                                center,
                                factor: 0.5,
                                axis: Axis::Diagonal,
                            }
                        };
                        hub.send(Event::Gesture(gesture)).ok();
                    }
                    _ => {
                        if let Some(code) = code_from_key(scancode) {
                            let status = if repeat {
                                ButtonStatus::Repeated
                            } else {
                                ButtonStatus::Pressed
                            };
                            inputs
                                .send(DeviceEvent::Button {
                                    time: seconds(timestamp),
                                    code,
                                    status,
                                })
                                .ok();
                        }
                    }
                },
                _ => {
                    if let Some(dev_evt) = device_event(sdl_evt) {
                        inputs.send(dev_evt).ok();
                    }
                }
            }
        }
    }
}

impl Platform for EmulatorPlatform {
    /// `PLATO_SLEEP_DELAYS`, seconds as `prepare,retry,sync_limit`, shortens them for the tests.
    fn sleep_delays(&self) -> Delays {
        let Ok(value) = env::var("PLATO_SLEEP_DELAYS") else {
            return Delays::default();
        };
        let secs: Vec<_> = value
            .split(',')
            .map(|s| Duration::from_secs(s.parse().expect("PLATO_SLEEP_DELAYS")))
            .collect();
        let [prepare, retry, sync_limit] = secs[..] else {
            panic!("PLATO_SLEEP_DELAYS: three values, not {value:?}")
        };
        Delays {
            prepare,
            retry,
            sync_limit,
        }
    }

    fn framebuffer(&mut self) -> Result<Box<dyn Framebuffer>, Error> {
        let (width, height) = CURRENT_DEVICE.dims;
        let window = self
            .video
            .window("Plato Emulator", width, height)
            .position_centered()
            .build()
            .unwrap();

        let mut canvas = window.into_canvas().software().build().unwrap();
        canvas.set_blend_mode(BlendMode::Blend);
        Ok(Box::new(FBCanvas(canvas)))
    }

    fn battery(&mut self) -> Result<Box<dyn Battery>, Error> {
        Ok(Box::new(FakeBattery::new()))
    }

    fn frontlight(&mut self, _levels: LightLevels) -> Result<Box<dyn Frontlight>, Error> {
        Ok(Box::new(LightLevels::default()))
    }

    fn start_inputs(
        &mut self,
        _context: &Context,
        hub: &Sender<Event>,
    ) -> Option<Sender<InputEvent>> {
        let (inputs, device_events) = mpsc::channel();
        let gestures = gesture_events(device_events);
        self.queries = env::var("PLATO_CONTROL_SOCKET")
            .ok()
            .map(|path| control::start(&path, inputs.clone()));

        let tx = hub.clone();
        thread::spawn(move || {
            while let Ok(evt) = gestures.recv() {
                tx.send(evt).ok();
                // Or the emulator would fall asleep while in use.
                tx.send(Event::Device(DeviceEvent::UserActivity)).ok();
            }
        });

        self.inputs = Some(inputs);
        self.hub = Some(hub.clone());
        None
    }

    fn ssh(&mut self) -> Option<Box<dyn Ssh>> {
        Some(Box::new(FakeSsh::default()))
    }

    fn rtc(&mut self) -> Option<Rtc> {
        None
    }

    fn next_event(
        &mut self,
        events: &Receiver<Event>,
        view: &dyn View,
        stage: Option<Stage>,
        context: &mut Context,
    ) -> Option<Event> {
        loop {
            // The main loop asks for the suspension again until a wake-up.
            if stage != Some(Stage::Suspending) {
                self.asleep = false;
            }
            self.read_window(context.display.rotation);
            // Queries wait for an empty queue: the answer to `state` must include what happened
            // before it was asked, such as the end of a sync.
            let event = match events.try_recv() {
                Ok(evt) => Ok(evt),
                Err(_) => {
                    self.answer_queries(view, stage, context);
                    events.recv_timeout(Duration::from_millis(20))
                }
            };
            match event {
                // Held by a script, or switched off before the simulated connection.
                Ok(Event::Device(DeviceEvent::NetUp))
                    if self.netup_held || context.wifi.radio() == Radio::Off =>
                {
                    ()
                }
                Ok(evt) => return Some(evt),
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// Simulates the radio: switched on, it connects 2 s later.
    fn apply_wifi(&mut self, action: Action, hub: &Sender<Event>) {
        if action == Action::SwitchOn {
            let hub = hub.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(2));
                hub.send(Event::Device(DeviceEvent::NetUp)).ok();
            });
        }
    }

    fn wait_for_wifi(&mut self) {}

    fn read_radio(&self) -> Option<Radio> {
        None
    }

    fn log_signal(&self) {}

    fn essid(&self) -> String {
        String::new()
    }

    fn suspend(&mut self) {
        self.asleep = true;
    }

    fn resume(&mut self) {}
}

#[inline]
fn seconds(timestamp: u32) -> f64 {
    timestamp as f64 / 1000.0
}

#[inline]
fn device_event(event: SdlEvent) -> Option<DeviceEvent> {
    match event {
        SdlEvent::MouseButtonDown {
            timestamp, x, y, ..
        } => Some(DeviceEvent::Finger {
            id: 0,
            status: FingerStatus::Down,
            position: pt!(x, y),
            time: seconds(timestamp),
        }),
        SdlEvent::MouseButtonUp {
            timestamp, x, y, ..
        } => Some(DeviceEvent::Finger {
            id: 0,
            status: FingerStatus::Up,
            position: pt!(x, y),
            time: seconds(timestamp),
        }),
        SdlEvent::MouseMotion {
            timestamp, x, y, ..
        } => Some(DeviceEvent::Finger {
            id: 0,
            status: FingerStatus::Motion,
            position: pt!(x, y),
            time: seconds(timestamp),
        }),
        _ => None,
    }
}

fn code_from_key(key: Scancode) -> Option<ButtonCode> {
    match key {
        Scancode::B => Some(ButtonCode::Backward),
        Scancode::F => Some(ButtonCode::Forward),
        Scancode::P => Some(ButtonCode::Power),
        Scancode::L => Some(ButtonCode::Light),
        Scancode::H => Some(ButtonCode::Home),
        Scancode::E => Some(ButtonCode::Erase),
        Scancode::G => Some(ButtonCode::Highlight),
        _ => None,
    }
}
