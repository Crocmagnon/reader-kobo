//! The main loop (`app::run`) without a window nor hardware: the sleep cover, sleeping on the
//! charger, plugging and unplugging the cable, USB sharing, powering off, a view that opens under
//! the sleep screen, a request that waits for the network, a low battery, a reboot from a book,
//! what is saved while reading and the frontlight window. The reader behaves as a Libra Colour,
//! which does not suspend while charging. The device and the working directory are those of the
//! process: one test at a time in each process.
#![allow(clippy::unwrap_used)] // `allow-unwrap-in-tests` does not reach the helpers.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use plato_app::app::{self, ExitStatus};
use plato_app::platform::Platform;
use plato_core::anyhow::Error;
use plato_core::battery::{Battery, Status};
use plato_core::color::{Color, BLACK};
use plato_core::context::Context;
use plato_core::document::TextLocation;
use plato_core::font::Fonts;
use plato_core::framebuffer::{Framebuffer, Pixmap, UpdateMode};
use plato_core::frontlight::{Frontlight, LightLevels};
use plato_core::geom::{CycleDir, DiagDir, Dir, Point, Rectangle};
use plato_core::gesture::GestureEvent;
use plato_core::input::{ButtonCode, ButtonStatus, DeviceEvent, InputEvent, PowerSource};
use plato_core::library::Library;
use plato_core::metadata::{Annotation, FileInfo, Info, ReaderInfo, SimpleStatus};
use plato_core::rtc::Rtc;
use plato_core::settings::{ImportSettings, IntermKind};
use plato_core::sleep::{Delays, Stage};
use plato_core::ssh::Ssh;
use plato_core::view::common::{locate, locate_by_id};
use plato_core::view::dialog::Dialog;
use plato_core::view::frontlight::FrontlightWindow;
use plato_core::view::home::Home;
use plato_core::view::intermission::Intermission;
use plato_core::view::reader::layout_setting::Stepper;
use plato_core::view::reader::Reader;
use plato_core::view::stepper_row::TouchZone;
use plato_core::view::{AppCmd, EntryId, Event, KeyboardEvent, View, ViewId};
use plato_core::wifi::{Action, Radio};
use plato_core::{pt, rect};
use zip::write::SimpleFileOptions;

const DELAYS: Delays = Delays {
    prepare: Duration::from_millis(100),
    retry: Duration::from_millis(200),
    sync_limit: Duration::from_secs(20),
};
/// Several retries of the suspension.
const SEVERAL_RETRIES: Duration = Duration::from_millis(1000);
/// How long a step of a scenario may wait.
const STEP_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Call {
    ApplyWifi(Action),
    WaitForWifi,
    Suspend,
    Resume,
}

/// What the test and the reader's hardware share.
#[derive(Clone)]
struct Hardware {
    capacity: Rc<Cell<f32>>,
    status: Rc<Cell<Status>>,
    light: Rc<Cell<LightLevels>>,
    calls: Rc<RefCell<Vec<Call>>>,
    /// Run once, by the next reading of the battery: the home view makes one as it is built.
    on_battery: Rc<RefCell<Option<Box<dyn FnOnce()>>>>,
}

impl Hardware {
    fn new() -> Hardware {
        Hardware {
            capacity: Rc::new(Cell::new(50.0)),
            status: Rc::new(Cell::new(Status::Discharging)),
            light: Rc::default(),
            calls: Rc::default(),
            on_battery: Rc::default(),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }

    fn count(&self, call: Call) -> usize {
        self.calls.borrow().iter().filter(|&&c| c == call).count()
    }
}

struct TestBattery(Hardware);

impl Battery for TestBattery {
    fn capacity(&mut self) -> Result<Vec<f32>, Error> {
        if let Some(hook) = self.0.on_battery.take() {
            hook();
        }
        Ok(vec![self.0.capacity.get()])
    }

    fn status(&mut self) -> Result<Vec<Status>, Error> {
        Ok(vec![self.0.status.get()])
    }
}

struct TestFrontlight(Hardware);

impl Frontlight for TestFrontlight {
    fn set_intensity(&mut self, intensity: f32) {
        self.0.light.set(LightLevels {
            intensity,
            ..self.0.light.get()
        });
    }

    fn set_warmth(&mut self, warmth: f32) {
        self.0.light.set(LightLevels {
            warmth,
            ..self.0.light.get()
        });
    }

    fn levels(&self) -> LightLevels {
        self.0.light.get()
    }
}

/// What a step of a scenario sees, once the loop has nothing left to handle.
struct Seen<'a> {
    view: &'a dyn View,
    stage: Option<Stage>,
    context: &'a Context,
}

impl Seen<'_> {
    fn sleep_screen(&self) -> bool {
        locate::<Intermission>(self.view).is_some()
    }

    /// The lines of the question on screen.
    fn question(&self) -> Option<&[String]> {
        let index = locate::<Dialog>(self.view)?;
        self.view
            .child(index)
            .downcast_ref::<Dialog>()
            .map(Dialog::lines)
    }

    /// The page of the open book.
    fn page(&self) -> Option<usize> {
        self.view
            .downcast_ref::<Reader>()
            .map(|reader| reader.location().1)
    }
}

enum Step {
    Send(Event),
    /// Waits for the condition, described for the failure message.
    Until(&'static str, Box<dyn FnMut(&Seen) -> bool>),
    /// Sends the event made from what the step sees.
    SendSeen(Box<dyn FnMut(&Seen) -> Event>),
    /// Lets time pass, the loop running.
    Pause(Duration),
    Do(Box<dyn FnMut(&Seen)>),
    /// Writes a reading position in the library, as a sync does for a closed book.
    Sync(PathBuf, ReaderInfo),
}

fn send(event: Event) -> Step {
    Step::Send(event)
}

fn device(event: DeviceEvent) -> Step {
    send(Event::Device(event))
}

/// The power button, pressed and released.
fn power() -> Step {
    device(DeviceEvent::Button {
        time: 0.0,
        code: ButtonCode::Power,
        status: ButtonStatus::Released,
    })
}

fn until(what: &'static str, condition: impl FnMut(&Seen) -> bool + 'static) -> Step {
    Step::Until(what, Box::new(condition))
}

fn then(action: impl FnMut(&Seen) + 'static) -> Step {
    Step::Do(Box::new(action))
}

/// An update of the screen: its zone and the gray level of its top left corner.
type Update = (Rectangle, u8);

/// The zone, mode and pixels of an update.
type Shown = (Rectangle, UpdateMode, Vec<u8>);

/// The screen of the Sage: its memory is black at the start, whatever the panel shows.
struct BlankScreen {
    pixmap: Pixmap,
    updates: Rc<RefCell<Vec<Update>>>,
    last: Rc<RefCell<Option<Shown>>>,
    /// The last update has not been waited for.
    drawing: Rc<Cell<bool>>,
    /// Kept here: a pixmap has no inversion nor dithering.
    inverted: bool,
    dithered: bool,
    /// Sees each update while the loop is busy making it.
    on_update: Box<dyn FnMut(&Rectangle)>,
}

impl BlankScreen {
    fn new(updates: Rc<RefCell<Vec<Update>>>) -> BlankScreen {
        let mut pixmap = Pixmap::new(1264, 1680, 1);
        pixmap.clear(BLACK);
        BlankScreen {
            pixmap,
            updates,
            last: Rc::default(),
            drawing: Rc::default(),
            inverted: false,
            dithered: false,
            on_update: Box::new(|_| ()),
        }
    }
}

impl Framebuffer for BlankScreen {
    fn starts_with_screen_content(&self) -> bool {
        false
    }
    fn update(&mut self, rect: &Rectangle, mode: UpdateMode) -> Result<u32, Error> {
        let corner = self
            .pixmap
            .get_pixel(rect.min.x as u32, rect.min.y as u32)
            .gray();
        self.updates.borrow_mut().push((*rect, corner));
        *self.last.borrow_mut() = Some((*rect, mode, self.pixmap.data.clone()));
        self.drawing.set(true);
        (self.on_update)(rect);
        self.pixmap.update(rect, mode)
    }
    fn wait(&self, token: u32) -> Result<i32, Error> {
        self.drawing.set(false);
        self.pixmap.wait(token)
    }
    fn set_pixel(&mut self, x: u32, y: u32, color: Color) {
        self.pixmap.set_pixel(x, y, color)
    }
    fn set_blended_pixel(&mut self, x: u32, y: u32, color: Color, alpha: f32) {
        self.pixmap.set_blended_pixel(x, y, color, alpha)
    }
    fn invert_region(&mut self, rect: &Rectangle) {
        self.pixmap.invert_region(rect)
    }
    fn shift_region(&mut self, rect: &Rectangle, drift: u8) {
        self.pixmap.shift_region(rect, drift)
    }
    fn save(&self, path: &str) -> Result<(), Error> {
        self.pixmap.save(path)
    }
    /// Each call is a quarter turn: a test turns it one way, then back.
    fn set_rotation(&mut self, _n: i8) -> Result<(u32, u32), Error> {
        self.pixmap = Pixmap::new(self.pixmap.height, self.pixmap.width, 1);
        Ok((self.pixmap.width, self.pixmap.height))
    }
    fn set_dithered(&mut self, enable: bool) {
        self.dithered = enable
    }
    fn set_inverted(&mut self, enable: bool) {
        self.inverted = enable
    }
    fn dithered(&self) -> bool {
        self.dithered
    }
    fn inverted(&self) -> bool {
        self.inverted
    }
    fn width(&self) -> u32 {
        self.pixmap.width()
    }
    fn height(&self) -> u32 {
        self.pixmap.height()
    }
}

struct TestPlatform {
    screen: Option<Box<dyn Framebuffer>>,
    hardware: Hardware,
    steps: VecDeque<Step>,
    step_started: Instant,
}

impl TestPlatform {
    fn next_step(&mut self) {
        self.steps.pop_front();
        self.step_started = Instant::now();
    }
}

impl Platform for TestPlatform {
    fn framebuffer(&mut self) -> Result<Box<dyn Framebuffer>, Error> {
        Ok(self.screen.take().unwrap())
    }

    fn battery(&mut self) -> Result<Box<dyn Battery>, Error> {
        Ok(Box::new(TestBattery(self.hardware.clone())))
    }

    fn frontlight(&mut self, levels: LightLevels) -> Result<Box<dyn Frontlight>, Error> {
        self.hardware.light.set(levels);
        Ok(Box::new(TestFrontlight(self.hardware.clone())))
    }

    fn start_inputs(
        &mut self,
        _context: &Context,
        _hub: &Sender<Event>,
    ) -> Option<Sender<InputEvent>> {
        None
    }

    fn ssh(&mut self) -> Option<Box<dyn Ssh>> {
        None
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
            let what = match self.steps.front() {
                Some(Step::Until(what, _)) => what,
                _ => "the queue of events to empty",
            };
            assert!(
                self.step_started.elapsed() < STEP_LIMIT,
                "stuck for {STEP_LIMIT:?} waiting for {what}; sleep stage {stage:?}, calls {:?}",
                self.hardware.calls()
            );
            // A step sees the result of all that happened before it.
            if let Ok(event) = events.try_recv() {
                return Some(event);
            }
            let seen = Seen {
                view,
                stage,
                context,
            };
            match self.steps.front_mut() {
                Some(Step::Send(event)) => {
                    let event = event.clone();
                    self.next_step();
                    return Some(event);
                }
                Some(Step::SendSeen(event)) => {
                    let event = event(&seen);
                    self.next_step();
                    return Some(event);
                }
                Some(Step::Until(_, condition)) => {
                    if condition(&seen) {
                        self.next_step();
                        continue;
                    }
                }
                Some(Step::Pause(duration)) => {
                    if self.step_started.elapsed() >= *duration {
                        self.next_step();
                        continue;
                    }
                }
                Some(Step::Do(action)) => {
                    action(&seen);
                    self.next_step();
                    continue;
                }
                Some(Step::Sync(path, reader)) => {
                    context.library.sync_reader_info(path, reader);
                    self.next_step();
                    continue;
                }
                None => panic!("the loop goes on after the last step of the scenario"),
            }
            if let Ok(event) = events.recv_timeout(Duration::from_millis(5)) {
                return Some(event);
            }
        }
    }

    fn apply_wifi(&mut self, action: Action, _hub: &Sender<Event>) {
        self.hardware
            .calls
            .borrow_mut()
            .push(Call::ApplyWifi(action));
    }

    fn wait_for_wifi(&mut self) {
        self.hardware.calls.borrow_mut().push(Call::WaitForWifi);
    }

    fn read_radio(&self) -> Option<Radio> {
        None
    }

    fn log_signal(&self) {}

    fn essid(&self) -> String {
        String::new()
    }

    fn sleep_delays(&self) -> Delays {
        DELAYS
    }

    fn suspend(&mut self) {
        self.hardware.calls.borrow_mut().push(Call::Suspend);
    }

    fn resume(&mut self) {
        self.hardware.calls.borrow_mut().push(Call::Resume);
    }
}

/// The reader of this process, alone to run, with new settings and an empty library in its
/// working directory.
fn reader() -> (MutexGuard<'static, Option<PathBuf>>, Hardware) {
    static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
    thread_local!(static CALLS: Cell<usize> = const { Cell::new(0) });
    let mut dir = DIR.lock().unwrap_or_else(PoisonError::into_inner);
    if dir.is_none() {
        // Before anything reads `CURRENT_DEVICE`.
        env::set_var("PRODUCT", "monza");
        env::set_var("MODEL_NUMBER", "390");
        for name in [
            "PLATO_USB_RESULT",
            "PLATO_UPDATE_REFUSED",
            "PLATO_USB_SUPERVISOR",
            "READER_KOBO_DIR",
        ] {
            env::remove_var(name);
        }
    }
    // Named after the test: with nextest, each has its own process and they run side by side.
    let test = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("main_loop")
        .join(thread::current().name().unwrap());
    let call = CALLS.get();
    CALLS.set(call + 1);
    if call == 0 {
        if let Err(error) = fs::remove_dir_all(&test) {
            assert!(
                error.kind() == ErrorKind::NotFound,
                "{}: {error}",
                test.display()
            );
        }
    }
    // A new folder at each call: the layout cache writer outlives `app::run`, and would write
    // into the library of the next run.
    let path = test.join(call.to_string());
    fs::create_dir_all(&path).unwrap();
    let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for name in ["css", "fonts", "icons", "keyboard-layouts"] {
        symlink(repository.join(name), path.join(name)).unwrap();
    }
    env::set_current_dir(&path).unwrap();
    let library = path.join("library");
    fs::create_dir(&library).unwrap();
    *dir = Some(path);
    fs::write(
        "Settings.toml",
        format!(
            r#"
selected-library = 0
wifi = "always"
frontlight = true
sleep-cover = true

[frontlight-levels]
intensity = 40.0
warmth = 20.0

[battery]
warn = 10.0
power-off = 3.0

[[libraries]]
name = "Test"
path = "{}"
"#,
            library.display()
        ),
    )
    .unwrap();
    (dir, Hardware::new())
}

fn run(hardware: &Hardware, steps: Vec<Step>) -> ExitStatus {
    run_on(Box::new(Pixmap::new(1264, 1680, 1)), hardware, steps)
}

fn run_on(screen: Box<dyn Framebuffer>, hardware: &Hardware, steps: Vec<Step>) -> ExitStatus {
    let mut platform = TestPlatform {
        screen: Some(screen),
        hardware: hardware.clone(),
        steps: steps.into(),
        step_started: Instant::now(),
    };
    let status = app::run(&mut platform).unwrap();
    assert!(
        platform.steps.is_empty(),
        "the loop ended {} steps before the end of the scenario",
        platform.steps.len()
    );
    status
}

fn lit(hardware: &Hardware) -> (f32, f32) {
    let levels = hardware.light.get();
    (levels.intensity, levels.warmth)
}

#[test]
fn closing_the_cover_suspends_and_opening_it_wakes_up() {
    let (_dir, hardware) = reader();
    let [asleep, suspended, awake] = [(); 3].map(|_| hardware.clone());
    let suspensions = Rc::new(Cell::new(0));
    let before = suspensions.clone();
    let [after, awake_since] = [(); 2].map(|_| hardware.clone());
    let status = run(
        &hardware,
        vec![
            then(move |_| assert_eq!(lit(&asleep), (40.0, 20.0))),
            device(DeviceEvent::CoverOn),
            then(|seen| assert!(seen.sleep_screen(), "no sleep screen over the closed cover")),
            until("the suspension", move |_| suspended.count(Call::Resume) > 0),
            then(move |seen| {
                assert!(seen.sleep_screen());
                assert_eq!(lit(&awake), (0.0, 0.0), "the light stayed on");
                let calls = awake.calls();
                assert!(
                    calls.starts_with(&[
                        Call::ApplyWifi(Action::SwitchOn),
                        Call::ApplyWifi(Action::SwitchOff),
                        Call::WaitForWifi,
                        Call::Suspend,
                        Call::Resume,
                    ]),
                    "{calls:?}"
                );
            }),
            device(DeviceEvent::CoverOff),
            then(move |seen| {
                assert_eq!(seen.stage, None, "still asleep with the cover open");
                assert!(!seen.sleep_screen(), "the sleep screen stayed");
                assert_eq!(lit(&after), (40.0, 20.0), "the light did not come back");
                assert_eq!(
                    after.calls().last(),
                    Some(&Call::ApplyWifi(Action::SwitchOn))
                );
                before.set(after.count(Call::Suspend));
            }),
            Step::Pause(SEVERAL_RETRIES),
            then(move |_| {
                assert_eq!(
                    awake_since.count(Call::Suspend),
                    suspensions.get(),
                    "suspended again after the wake-up"
                )
            }),
            device(DeviceEvent::CoverOn),
            then(|seen| assert!(seen.sleep_screen(), "the cover works only once")),
            device(DeviceEvent::CoverOff),
            then(|seen| assert_eq!(seen.stage, None, "still asleep after the second opening")),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    assert!(status == ExitStatus::Quit);
}

#[test]
fn asleep_on_the_charger_it_waits_until_it_runs_on_battery() {
    let (_dir, hardware) = reader();
    hardware.status.set(Status::Charging);
    let [charging, unplugged, suspended] = [(); 3].map(|_| hardware.clone());
    let status = run(
        &hardware,
        vec![
            power(),
            until("the end of the preparation", |seen| {
                seen.stage == Some(Stage::Suspending)
            }),
            Step::Pause(SEVERAL_RETRIES),
            then(move |seen| {
                assert_eq!(seen.stage, Some(Stage::Suspending));
                assert!(seen.sleep_screen());
                assert_eq!(charging.count(Call::Suspend), 0, "suspended while charging");
                unplugged.status.set(Status::Discharging);
            }),
            until("the suspension once on battery", move |_| {
                suspended.count(Call::Suspend) > 0
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    assert!(status == ExitStatus::Quit);
}

#[test]
fn unplugged_while_waiting_for_the_charger_to_go_it_suspends_without_waking_up() {
    let (_dir, hardware) = reader();
    hardware.status.set(Status::Charging);
    let [unplugged, suspended] = [(); 2].map(|_| hardware.clone());
    run(
        &hardware,
        vec![
            power(),
            until("the end of the preparation", |seen| {
                seen.stage == Some(Stage::Suspending)
            }),
            Step::Pause(SEVERAL_RETRIES),
            Step::SendSeen(Box::new(move |_| {
                unplugged.status.set(Status::Discharging);
                Event::Device(DeviceEvent::Unplug(PowerSource::Wall))
            })),
            then(|seen| {
                assert_eq!(seen.stage, Some(Stage::Suspending), "woken by the unplug");
                assert!(seen.sleep_screen());
            }),
            until("the suspension once on battery", move |_| {
                suspended.count(Call::Suspend) > 0
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

#[test]
fn a_charger_asks_nothing_and_leaves_the_reader_asleep() {
    let (_dir, hardware) = reader();
    let plug = || device(DeviceEvent::Plug(PowerSource::Wall));
    let unplug = || device(DeviceEvent::Unplug(PowerSource::Wall));
    run(
        &hardware,
        vec![
            plug(),
            then(|seen| assert_eq!(seen.question(), None)),
            unplug(),
            // The battery stays `Discharging`: charging, a Libra Colour would hold the suspension
            // back. Only a model that sleeps on its charger (H2O, Sage) wakes at the unplug.
            power(),
            until("the end of the preparation", |seen| {
                seen.stage == Some(Stage::Suspending)
            }),
            plug(),
            then(|seen| {
                assert_eq!(seen.stage, Some(Stage::Suspending), "woken by the charger");
                assert!(seen.sleep_screen());
                assert_eq!(seen.question(), None);
            }),
            unplug(),
            then(|seen| assert_eq!(seen.stage, None, "still asleep once unplugged")),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

#[test]
fn a_computer_cable_wakes_the_reader_and_asks_to_share_unless_the_cover_is_closed() {
    let (_dir, hardware) = reader();
    let asleep = || {
        until("the end of the preparation", |seen| {
            seen.stage == Some(Stage::Suspending)
        })
    };
    let plug = || device(DeviceEvent::Plug(PowerSource::Host));
    run(
        &hardware,
        vec![
            device(DeviceEvent::CoverOn),
            asleep(),
            plug(),
            then(|seen| {
                assert_eq!(seen.stage, Some(Stage::Suspending), "woken under the cover");
                assert_eq!(seen.question(), None);
            }),
            device(DeviceEvent::Unplug(PowerSource::Host)),
            then(|seen| {
                assert_eq!(
                    seen.stage,
                    Some(Stage::Suspending),
                    "woken by the unplug under the cover"
                )
            }),
            device(DeviceEvent::CoverOff),
            power(),
            asleep(),
            plug(),
            then(|seen| {
                assert_eq!(seen.stage, None, "still asleep with a computer plugged");
                assert!(!seen.sleep_screen());
                assert_eq!(
                    seen.question(),
                    Some(&["Activer le lecteur USB ?".to_string()][..])
                );
            }),
            plug(),
            then(|seen| {
                let questions = seen.view.children().iter().filter(|c| c.is::<Dialog>());
                assert_eq!(questions.count(), 1, "asked twice for one cable");
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

/// What the Kobo's launcher sets to allow USB sharing, removed for the tests that follow.
struct Supervisor;

impl Supervisor {
    fn new() -> Supervisor {
        env::set_var("PLATO_USB_SUPERVISOR", "1");
        Supervisor
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        env::remove_var("PLATO_USB_SUPERVISOR");
    }
}

#[test]
fn with_auto_share_a_computer_cable_shares_without_asking() {
    let (_dir, hardware) = reader();
    let _supervisor = Supervisor::new();
    let settings = fs::read_to_string("Settings.toml").unwrap();
    fs::write("Settings.toml", format!("auto-share = true\n{settings}")).unwrap();
    let status = run(
        &hardware,
        vec![device(DeviceEvent::Plug(PowerSource::Host))],
    );
    assert!(status == ExitStatus::Share);
}

/// The pixels of the screen of `kind`.
fn intermission(kind: IntermKind, context: &Context) -> Vec<u8> {
    let mut screen = Pixmap::new(1264, 1680, 1);
    let view = Intermission::new(context.fb.rect(), kind, context);
    view.render(&mut screen, *view.rect(), &mut Fonts::load().unwrap());
    screen.data
}

/// Opens a book, turns a page and runs `leaving`, which ends the loop: the last update must show
/// the whole `kind` screen with a full refresh, and the next start must find the page turned to.
fn leaving_a_book(
    dir: &Option<PathBuf>,
    hardware: &Hardware,
    kind: IntermKind,
    leaving: Vec<Step>,
) -> ExitStatus {
    let page = Rc::new(Cell::new(None));
    let [first, turned, reopened] = [(); 3].map(|_| page.clone());
    let expected = Rc::new(RefCell::new(Vec::new()));
    let drawn = expected.clone();
    let screen = BlankScreen::new(Rc::default());
    let last = screen.last.clone();
    let drawing = screen.drawing.clone();
    let mut steps = vec![
        send(Event::Open(Box::new(text_book(dir)))),
        then(move |seen| first.set(seen.page())),
        send(Event::Page(CycleDir::Next)),
        then(move |seen| {
            assert!(seen.page() > turned.get(), "still on the first page");
            turned.set(seen.page());
            *drawn.borrow_mut() = intermission(kind, seen.context);
        }),
    ];
    steps.extend(leaving);
    let status = run_on(Box::new(screen), hardware, steps);

    let (rect, mode, pixels) = last.take().unwrap();
    assert_eq!((rect, mode), (rect![0, 0, 1264, 1680], UpdateMode::Full));
    assert!(pixels == *expected.borrow(), "not the expected screen");
    // The launcher cuts the power at once.
    assert!(
        status != ExitStatus::PowerOff || !drawing.get(),
        "the screen is still being drawn"
    );

    run(
        hardware,
        vec![
            then(move |seen| assert_eq!(seen.page(), reopened.get(), "the page was not saved")),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    status
}

#[test]
fn sharing_from_a_book_shows_the_share_screen_and_keeps_its_page() {
    let (dir, hardware) = reader();
    let _supervisor = Supervisor::new();
    let shared = hardware.clone();
    let status = leaving_a_book(
        &dir,
        &hardware,
        IntermKind::Share,
        vec![
            device(DeviceEvent::Plug(PowerSource::Host)),
            then(move |seen| {
                assert!(seen.question().is_some(), "no question");
                assert_eq!(shared.count(Call::ApplyWifi(Action::SwitchOff)), 0);
            }),
            // What the OK button of the question sends.
            send(Event::Validate),
        ],
    );
    assert!(status == ExitStatus::Share);
    assert_eq!(hardware.count(Call::ApplyWifi(Action::SwitchOff)), 1);
}

#[test]
fn holding_the_power_button_in_a_book_shows_the_power_off_screen_and_keeps_its_page() {
    let (dir, hardware) = reader();
    let status = leaving_a_book(
        &dir,
        &hardware,
        IntermKind::PowerOff,
        vec![send(Event::Gesture(GestureEvent::HoldButtonLong(
            ButtonCode::Power,
        )))],
    );
    assert!(status == ExitStatus::PowerOff);
}

#[test]
fn a_low_battery_in_a_book_shows_the_power_off_screen_and_keeps_its_page() {
    let (dir, hardware) = reader();
    let empty = hardware.clone();
    let status = leaving_a_book(
        &dir,
        &hardware,
        IntermKind::PowerOff,
        vec![
            then(move |_| empty.capacity.set(2.0)),
            send(Event::CheckBattery),
        ],
    );
    assert!(status == ExitStatus::PowerOff);
}

/// Covers the open book with the system information, then takes the `leaving` step.
fn from_under_another_view(leaving: Step) -> Vec<Step> {
    vec![
        send(Event::Select(EntryId::SystemInfo)),
        then(|seen| {
            let reader = seen.view.downcast_ref::<Reader>();
            assert!(
                reader.is_some_and(Reader::is_ephemeral),
                "the book is not covered"
            );
        }),
        leaving,
    ]
}

#[test]
fn powering_off_keeps_the_page_of_a_book_under_another_view() {
    let (dir, hardware) = reader();
    let hold = send(Event::Gesture(GestureEvent::HoldButtonLong(
        ButtonCode::Power,
    )));
    let status = leaving_a_book(
        &dir,
        &hardware,
        IntermKind::PowerOff,
        from_under_another_view(hold),
    );
    assert!(status == ExitStatus::PowerOff);
}

#[test]
fn sharing_keeps_the_page_of_a_book_under_another_view() {
    let (dir, hardware) = reader();
    let _supervisor = Supervisor::new();
    let status = leaving_a_book(
        &dir,
        &hardware,
        IntermKind::Share,
        from_under_another_view(send(Event::PrepareShare)),
    );
    assert!(status == ExitStatus::Share);
}

#[test]
fn powering_off_saves_the_levels_of_the_light() {
    let (_dir, hardware) = reader();
    let [changed, restarted] = [(); 2].map(|_| hardware.clone());
    let status = run(
        &hardware,
        vec![
            then(move |_| {
                changed.light.set(LightLevels {
                    intensity: 55.0,
                    warmth: 30.0,
                })
            }),
            send(Event::Gesture(GestureEvent::HoldButtonLong(
                ButtonCode::Power,
            ))),
        ],
    );
    assert!(status == ExitStatus::PowerOff);
    run(
        &hardware,
        vec![
            then(move |_| assert_eq!(lit(&restarted), (55.0, 30.0))),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

#[test]
fn sharing_waits_for_the_wifi_and_turns_the_light_off_keeping_its_levels() {
    let (_dir, hardware) = reader();
    let _supervisor = Supervisor::new();
    let status = run(&hardware, vec![send(Event::PrepareShare)]);
    assert!(status == ExitStatus::Share);
    assert_eq!(lit(&hardware), (0.0, 0.0), "the light stayed on");
    assert_eq!(
        hardware.calls().last(),
        Some(&Call::WaitForWifi),
        "left before the Wi-Fi was off"
    );
    let restarted = hardware.clone();
    run(
        &hardware,
        vec![
            then(move |_| assert_eq!(lit(&restarted), (40.0, 20.0))),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

/// The power button pressed just before a view opens is handled first.
#[test]
fn a_view_that_opens_under_the_sleep_screen_waits_for_the_wake_up() {
    let book = {
        let (dir, _) = reader();
        text_book(&dir)
    };
    for opening in [
        Event::OpenHtml("<p>An article.</p>".to_string(), None),
        Event::Open(Box::new(book)),
        Event::Select(EntryId::SystemInfo),
        Event::Select(EntryId::Launch(AppCmd::Dictionary {
            query: String::new(),
            language: String::new(),
        })),
    ] {
        let name = format!("{opening:?}");
        let [under, opened, once] = [(); 3].map(|_| name.clone());
        let (dir, hardware) = reader();
        text_book(&dir);
        let suspended = hardware.clone();
        let status = run(
            &hardware,
            vec![
                power(),
                send(opening),
                then(move |seen| {
                    assert!(seen.sleep_screen(), "drawn over the sleep screen: {under}")
                }),
                until("the suspension", move |_| suspended.count(Call::Resume) > 0),
                power(),
                then(move |seen| {
                    assert!(!seen.sleep_screen(), "the sleep screen stayed: {opened}");
                    assert!(
                        !seen.view.is::<Home>(),
                        "not opened at the wake-up: {opened}"
                    );
                }),
                send(Event::Back),
                until("the library", |seen| seen.view.is::<Home>()),
                power(),
                power(),
                then(move |seen| {
                    assert!(
                        seen.view.is::<Home>(),
                        "opened again at the next wake-up: {once}"
                    )
                }),
                send(Event::Select(EntryId::Quit)),
            ],
        );
        assert!(status == ExitStatus::Quit);
    }
}

#[test]
fn a_book_opened_at_the_wake_up_has_the_position_synced_meanwhile() {
    const RECEIVED: usize = 5000;
    let (dir, hardware) = reader();
    let book = text_book(&dir);
    let path = book.file.path.clone();
    let at = |current_page| ReaderInfo {
        current_page,
        ..ReaderInfo::default()
    };
    run(
        &hardware,
        vec![
            power(),
            send(Event::Open(Box::new(Info {
                reader: Some(at(0)),
                ..book
            }))),
            Step::Sync(path, at(RECEIVED)),
            power(),
            then(|seen| {
                let page = seen.page().unwrap();
                assert!(
                    page > 0 && page <= RECEIVED,
                    "not the page received: {page}"
                );
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

#[test]
fn a_low_battery_warns_then_powers_off() {
    const WARNING: &str = "Batterie faible.";
    let (_dir, hardware) = reader();
    let [low, empty] = [(); 2].map(|_| hardware.clone());
    let status = run(
        &hardware,
        vec![
            send(Event::CheckBattery),
            then(move |seen| {
                assert_eq!(
                    seen.context.notices.message(),
                    None,
                    "warned with half a battery"
                );
                low.capacity.set(8.0);
            }),
            send(Event::CheckBattery),
            then(move |seen| {
                assert_eq!(seen.context.notices.message(), Some(WARNING));
                empty.capacity.set(2.0);
            }),
            send(Event::CheckBattery),
        ],
    );
    assert!(status == ExitStatus::PowerOff);
}

#[test]
fn rebooting_from_a_book_keeps_its_page() {
    let (dir, hardware) = reader();
    let book = text_book(&dir);
    let page = Rc::new(Cell::new(None));
    let [opened, first, turned, reopened] = [(); 4].map(|_| page.clone());

    // Saves the first page: only the reboot can then save the second one.
    run(
        &hardware,
        vec![
            send(Event::Open(Box::new(book))),
            then(move |seen| {
                opened.set(seen.page());
                assert!(seen.page().is_some(), "the book did not open");
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );

    let status = run(
        &hardware,
        vec![
            then(move |seen| assert_eq!(seen.page(), first.get(), "the book did not reopen")),
            send(Event::Page(CycleDir::Next)),
            then(move |seen| {
                assert!(seen.page() > turned.get(), "still on the first page");
                turned.set(seen.page());
            }),
            send(Event::Select(EntryId::Reboot)),
        ],
    );
    assert!(status == ExitStatus::Reboot);

    run(
        &hardware,
        vec![
            then(move |seen| {
                assert_eq!(
                    seen.page(),
                    reopened.get(),
                    "not the page left at the reboot"
                )
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

#[test]
fn a_book_that_reopens_slowly_shows_the_timer_on_white() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let epub = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contrib/unicode_test.epub");
    let size = fs::copy(epub, library.join("book.epub")).unwrap();
    let file = FileInfo {
        path: PathBuf::from("book.epub"),
        kind: "epub".to_string(),
        size,
    };
    let in_long_chapter = ReaderInfo {
        current_page: 20_000,
        ..ReaderInfo::default()
    };
    // With its layout in the cache, the book would open at once, without the timer:
    // a file in place of the cache's directory prevents any write to it.
    fs::write(library.join(".layout-cache"), "").unwrap();
    let in_book = || until("the book", |seen| seen.page().is_some());
    run(
        &hardware,
        vec![
            send(Event::Open(Box::new(Info {
                file,
                reader: Some(in_long_chapter),
                ..Info::default()
            }))),
            in_book(),
            send(Event::Select(EntryId::Quit)),
        ],
    );

    let updates = Rc::new(RefCell::new(Vec::new()));
    run_on(
        Box::new(BlankScreen::new(updates.clone())),
        &hardware,
        vec![in_book(), send(Event::Select(EntryId::Quit))],
    );
    let center = pt!(1264 / 2, 1680 / 2);
    let timer = rect![center - pt!(84, 84), center + pt!(84, 84)];
    let updates = updates.borrow();
    let corner = updates
        .iter()
        .find(|(rect, _)| *rect == timer)
        .map(|(_, corner)| *corner);
    assert_eq!(
        corner,
        Some(255),
        "none: no timer; 0: on a black square; {updates:?}"
    );
}

/// The line of the frontlight window that inverts the colours.
fn invert_row(seen: &Seen) -> Rectangle {
    let window = locate::<FrontlightWindow>(seen.view).expect("the frontlight window is closed");
    *seen
        .view
        .child(window)
        .children()
        .iter()
        .find(|child| child.is::<TouchZone>())
        .expect("no line to invert the colours")
        .rect()
}

fn tap_invert_row() -> Step {
    Step::SendSeen(Box::new(|seen| {
        let rect = invert_row(seen);
        Event::Gesture(GestureEvent::Tap(pt!(
            (rect.min.x + rect.max.x) / 2,
            (rect.min.y + rect.max.y) / 2
        )))
    }))
}

/// Checks that the colours are `inverted` and keeps what the line then shows.
fn colours(inverted: bool, shown: Rc<RefCell<Vec<Vec<u8>>>>) -> Step {
    then(move |seen| {
        assert_eq!(
            (seen.context.fb.inverted(), seen.context.settings.inverted),
            (inverted, inverted)
        );
        let rect = invert_row(seen);
        seen.context.fb.save("screen.png").unwrap();
        let screen = Pixmap::from_png("screen.png").unwrap();
        let stride = screen.data.len() / screen.height as usize;
        let pixel = stride / screen.width as usize;
        shown.borrow_mut().push(
            (rect.min.y..rect.max.y)
                .flat_map(|y| {
                    let line = y as usize * stride;
                    screen.data
                        [line + rect.min.x as usize * pixel..line + rect.max.x as usize * pixel]
                        .to_vec()
                })
                .collect(),
        );
    })
}

/// A long book in the library.
fn text_book(dir: &Option<PathBuf>) -> Info {
    let paragraphs = "<p>A paragraph of the book.</p>".repeat(500);
    epub_book(dir, format!("<html><body>{paragraphs}</body></html>"))
}

/// The EPUB `book.epub` in the library, made of the single chapter `chapter`.
fn epub_book(dir: &Option<PathBuf>, chapter: String) -> Info {
    let files = [
        (
            "META-INF/container.xml",
            r#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#
                .to_string(),
        ),
        (
            "c.opf",
            r#"<package><manifest><item id="a" href="a.xhtml"/></manifest>
<spine><itemref idref="a"/></spine></package>"#
                .to_string(),
        ),
        ("a.xhtml", chapter),
    ];
    let path = dir.as_ref().unwrap().join("library/book.epub");
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    for (name, content) in files {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let file = FileInfo {
        path: PathBuf::from("book.epub"),
        kind: "epub".to_string(),
        size: fs::metadata(&path).unwrap().len(),
    };
    Info {
        file,
        ..Info::default()
    }
}

/// A book left zoomed by an earlier version is shown as any other.
#[test]
fn an_epub_has_no_zoom_left_from_an_earlier_version() {
    let (dir, hardware) = reader();
    let mut book = text_book(&dir);
    book.reader = Some(
        serde_json::from_value(serde_json::json!({
            "opened": "2026-01-01 10:00:00",
            "currentPage": 0,
            "pagesCount": 1,
            "zoomMode": { "Custom": 2.5 },
            "scrollMode": "Page",
            "pageOffset": { "x": 300, "y": 400 },
            "bookmarks": [0]
        }))
        .unwrap(),
    );
    // Closing the book saves its state.
    run(
        &hardware,
        vec![
            send(Event::Open(Box::new(book))),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    let library = dir.as_ref().unwrap().join("library");
    let saved = serde_json::to_value(after_a_crash_in(&library, "book.epub")).unwrap();
    for key in ["zoomMode", "scrollMode", "pageOffset"] {
        assert_eq!(saved.get(key), None, "{saved}");
    }
    assert_eq!(saved["bookmarks"], serde_json::json!([0]));
}

#[test]
fn the_frontlight_window_inverts_the_colours_and_shows_it() {
    for in_book in [false, true] {
        let (dir, hardware) = reader();
        let book = text_book(&dir);
        let shown = Rc::new(RefCell::new(Vec::new()));
        let mut steps = Vec::new();
        if in_book {
            steps.push(send(Event::Open(Box::new(book))));
        }
        steps.extend([
            send(Event::Show(ViewId::Frontlight)),
            colours(false, shown.clone()),
            tap_invert_row(),
            colours(true, shown.clone()),
            tap_invert_row(),
            colours(false, shown.clone()),
            // Changed from elsewhere, as by the main menu.
            send(Event::Select(EntryId::ToggleInverted)),
            colours(true, shown.clone()),
            send(Event::Select(EntryId::Quit)),
        ]);
        run_on(Box::new(BlankScreen::new(Rc::default())), &hardware, steps);
        let shown = shown.borrow();
        assert!(
            shown[0] != shown[1],
            "the line does not show the inversion (in a book: {in_book})"
        );
        assert!(
            shown[2] == shown[0] && shown[3] == shown[1],
            "the line lies (in a book: {in_book})"
        );
        assert!(fs::read_to_string("Settings.toml")
            .unwrap()
            .contains("\ninverted = true"));
    }
}

#[test]
fn the_corner_gesture_toggles_the_light_whatever_presets_the_settings_hold() {
    let (dir, hardware) = reader();
    let book = text_book(&dir);
    let mut settings = fs::read_to_string("Settings.toml").unwrap();
    for (timestamp, intensity) in [(480, 10.0), (1200, 80.0)] {
        settings += &format!("\n[[frontlight-presets]]\ntimestamp = {timestamp}\n\
                              [frontlight-presets.frontlightLevels]\nintensity = {intensity:.1}\nwarmth = 0.0\n");
    }
    fs::write("Settings.toml", settings).unwrap();
    let corner = || {
        send(Event::Gesture(GestureEvent::Corner {
            dir: DiagDir::SouthWest,
            start: pt!(300, 1400),
            end: pt!(20, 1660),
        }))
    };
    run(
        &hardware,
        vec![
            send(Event::Open(Box::new(book))),
            corner(),
            then(|seen| assert!(!seen.context.settings.frontlight, "the light stayed on")),
            corner(),
            then(|seen| assert!(seen.context.settings.frontlight, "the light stayed off")),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

#[test]
fn the_frontlight_window_of_a_book_follows_the_rotation() {
    let (dir, hardware) = reader();
    let book = text_book(&dir);
    let turn = || {
        Step::SendSeen(Box::new(|seen| {
            Event::Select(EntryId::Rotate((seen.context.display.rotation + 1) % 4))
        }))
    };
    let centered = || {
        then(|seen| {
            let window =
                locate::<FrontlightWindow>(seen.view).expect("the frontlight window is closed");
            let rect = *seen.view.child(window).rect();
            let width = seen.context.display.dims.0 as i32;
            assert_eq!(
                rect.min.x,
                width - rect.max.x,
                "{rect} on a screen {width} wide"
            );
        })
    };
    run_on(
        Box::new(BlankScreen::new(Rc::default())),
        &hardware,
        vec![
            send(Event::Open(Box::new(book))),
            send(Event::Show(ViewId::Frontlight)),
            centered(),
            turn(),
            centered(),
            turn(),
            centered(),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

/// The list of books of the last update: between the top and bottom bars, the clock left out.
fn list_of(shown: &RefCell<Option<Shown>>) -> Vec<u8> {
    shown.borrow().as_ref().unwrap().2[150 * 1264..1500 * 1264].to_vec()
}

#[test]
fn a_highlighted_book_marked_new_is_listed_and_reopened_as_new() {
    let (dir, hardware) = reader();
    let path = text_book(&dir).file.path;
    let mut library = Library::new(dir.as_ref().unwrap().join("library")).unwrap();
    library.import(&ImportSettings::default());
    library.flush();
    drop(library);
    // Only a new book takes the dithering of its kind.
    let settings = fs::read_to_string("Settings.toml").unwrap();
    fs::write(
        "Settings.toml",
        format!("{settings}\n[reader]\ndithered-kinds = [\"epub\"]\n"),
    )
    .unwrap();

    let screen = BlankScreen::new(Rc::default());
    let [listed_new, read, unread] = [(); 3].map(|_| screen.last.clone());
    let new_list = Rc::new(RefCell::new(Vec::new()));
    let [kept, compared, expected] = [(); 3].map(|_| new_list.clone());
    let start = Rc::new(Cell::new(None));
    let first = start.clone();
    let tap = || send(Event::Gesture(GestureEvent::Tap(pt!(500, 290))));
    let annotated = ReaderInfo {
        current_page: 3000,
        annotations: vec![Default::default()],
        ..ReaderInfo::default()
    };
    let shown_path = path.clone();
    run_on(
        Box::new(screen),
        &hardware,
        vec![
            Step::Pause(SEVERAL_RETRIES),
            then(move |_| *kept.borrow_mut() = list_of(&listed_new)),
            tap(),
            then(move |seen| {
                first.set(seen.page());
                assert!(seen.page().is_some(), "the book did not open");
            }),
            send(Event::Back),
            Step::Sync(path.clone(), annotated),
            send(Event::Select(EntryId::SetStatus(
                path.clone(),
                SimpleStatus::Reading,
            ))),
            then(move |_| {
                assert!(list_of(&read) != *compared.borrow(), "listed as new");
            }),
            send(Event::Select(EntryId::SetStatus(path, SimpleStatus::New))),
            until("the list of a new book", move |_| {
                list_of(&unread) == *expected.borrow()
            }),
            tap(),
            then(move |seen| {
                assert_eq!(seen.page(), start.get(), "not opened at the start");
                assert!(seen.context.fb.dithered(), "not opened as a new book");
                let info = seen.context.library.book(&shown_path).unwrap();
                assert_eq!(info.reader.unwrap().annotations.len(), 1);
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

/// The reading state that a start after a crash would find: nothing was closed.
fn after_a_crash(library: &Path) -> ReaderInfo {
    after_a_crash_in(library, "book.epub")
}

fn after_a_crash_in(library: &Path, book: &str) -> ReaderInfo {
    let mut library = Library::new(library).unwrap();
    library.import(&ImportSettings::default());
    let info = library
        .db
        .values()
        .find(|info| info.file.path == Path::new(book));
    info.expect("the book is not in the library")
        .reader
        .clone()
        .unwrap_or_default()
}

#[test]
fn the_position_reached_is_saved_every_few_pages() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let next = || send(Event::Page(CycleDir::Next));
    let saved = Rc::new(Cell::new(0));
    let saved_on_disk = |saved: Rc<Cell<usize>>, library: PathBuf| {
        then(move |seen| {
            assert_eq!(
                Some(after_a_crash(&library).current_page),
                seen.page(),
                "the page shown is not on disk"
            );
            saved.set(seen.page().unwrap());
        })
    };
    let [kept, checked] = [(); 2].map(|_| saved.clone());
    let (four, one) = (library.clone(), library.clone());
    let mut steps = vec![
        send(Event::Open(Box::new(text_book(&dir)))),
        next(),
        next(),
        next(),
        next(),
    ];
    steps.push(then(move |_| {
        assert_eq!(after_a_crash(&four).current_page, 0, "saved at every page")
    }));
    steps.extend([
        next(),
        saved_on_disk(saved.clone(), library.clone()),
        next(),
        next(),
        next(),
        next(),
    ]);
    steps.push(then(move |_| {
        assert_eq!(
            after_a_crash(&one).current_page,
            kept.get(),
            "saved at every page"
        )
    }));
    // A jump counts as a page turned.
    steps.extend([
        send(Event::GoTo(0)),
        saved_on_disk(checked, library),
        send(Event::Select(EntryId::Quit)),
    ]);
    run(&hardware, steps);
}

/// A position received from another e-reader can point within a page. The page's start saved in
/// its place would be sent back to reader-hub as a page turned here.
#[test]
fn a_position_within_the_page_opened_is_kept_after_reading_on_and_back() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    // An EPUB: its positions are offsets in the text, as reader-hub's.
    let epub = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contrib/unicode_test.epub");
    let size = fs::copy(epub, library.join("book.epub")).unwrap();
    let file = FileInfo {
        path: PathBuf::from("book.epub"),
        kind: "epub".to_string(),
        size,
    };
    let book = Info {
        file,
        ..Info::default()
    };
    let second = Rc::new(Cell::new(0));
    let found = second.clone();
    run(
        &hardware,
        vec![
            send(Event::Open(Box::new(book.clone()))),
            send(Event::Page(CycleDir::Next)),
            then(move |seen| found.set(seen.page().unwrap())),
            send(Event::Select(EntryId::Quit)),
        ],
    );

    let second = second.get();
    let mut lib = Library::new(&library).unwrap();
    lib.import(&ImportSettings::default());
    lib.sync_reader_info(
        "book.epub",
        &ReaderInfo {
            current_page: second + 1,
            ..ReaderInfo::default()
        },
    );
    lib.flush();
    // The book reopens at the start.
    let mut steps = vec![then(move |seen| {
        assert_eq!(seen.page(), Some(second), "not on the second page")
    })];
    steps.extend((0..5).map(|_| send(Event::Page(CycleDir::Next))));
    steps.push(send(Event::GoTo(second)));
    steps.extend([
        then(move |seen| assert_eq!(seen.page(), Some(second), "not back on the second page")),
        send(Event::Select(EntryId::Quit)),
    ]);
    run(&hardware, steps);
    assert_eq!(
        after_a_crash_in(&library, "book.epub").current_page,
        second + 1,
        "the position within the page is lost"
    );
}

/// The page shown after a change of size starts before the position saved at the sleep: saving
/// that start instead would move the position back, and send it to reader-hub.
#[test]
fn a_change_of_size_after_a_save_does_not_move_the_position_back() {
    // One page read, the larger page can hold the position of the opening too.
    for turns in [1, 6] {
        let (dir, hardware) = reader();
        let library = dir.as_ref().unwrap().join("library");
        let epub =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contrib/unicode_test.epub");
        let size = fs::copy(epub, library.join("book.epub")).unwrap();
        let file = FileInfo {
            path: PathBuf::from("book.epub"),
            kind: "epub".to_string(),
            size,
        };
        let asleep = Rc::new(Cell::new(0));
        let found = asleep.clone();
        let suspended = hardware.clone();
        let saved = library.clone();
        let mut steps = vec![send(Event::Open(Box::new(Info {
            file,
            ..Info::default()
        })))];
        steps.extend((0..turns).map(|_| send(Event::Page(CycleDir::Next))));
        steps.extend([
            device(DeviceEvent::CoverOn),
            // The position is written at the end of the preparation, not when the cover closes.
            until("the suspension", move |_| {
                suspended.count(Call::Suspend) > 0
            }),
            device(DeviceEvent::CoverOff),
            then(move |_| found.set(after_a_crash_in(&saved, "book.epub").current_page)),
        ]);
        steps.extend((0..3).map(|_| send(Event::StepLayout(Stepper::FontSize, false))));
        steps.push(send(Event::Select(EntryId::Quit)));
        run(&hardware, steps);
        assert_eq!(
            after_a_crash_in(&library, "book.epub").current_page,
            asleep.get(),
            "after {turns} pages"
        );
    }
}

#[test]
fn highlights_notes_and_bookmarks_are_saved_at_once() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let check = |what: &'static str, holds: fn(&ReaderInfo) -> bool| {
        let library = library.clone();
        then(move |_| assert!(holds(&after_a_crash(&library)), "not on disk: {what}"))
    };
    let with_highlight = |event: fn([TextLocation; 2]) -> EntryId| {
        let library = library.clone();
        Step::SendSeen(Box::new(move |_| {
            Event::Select(event(after_a_crash(&library).annotations[0].selection))
        }))
    };
    let hold = || {
        send(Event::Gesture(GestureEvent::HoldFingerShort(
            pt!(150, 150),
            0,
        )))
    };
    let corner = || send(Event::Gesture(GestureEvent::Tap(pt!(1250, 10))));
    // Typed on the keyboard: the input field then submits the note as it does for a finger.
    let note = |text: char| {
        [
            send(Event::Keyboard(KeyboardEvent::Append(text))),
            send(Event::Keyboard(KeyboardEvent::Submit)),
        ]
    };
    let states = library.join(".reading-states");
    let (broken, mended) = (states.clone(), states);
    let mut steps = vec![
        send(Event::Open(Box::new(text_book(&dir)))),
        hold(),
        send(Event::Select(EntryId::HighlightSelection)),
        check("the highlight", |r| r.annotations.len() == 1),
        with_highlight(EntryId::EditAnnotationNote),
    ];
    steps.extend(note('a'));
    steps.extend([
        check("the note added", |r| r.annotations[0].note == "a"),
        with_highlight(EntryId::RemoveAnnotationNote),
        check("the note removed", |r| r.annotations[0].note.is_empty()),
        with_highlight(EntryId::RemoveAnnotation),
        check("the highlight removed", |r| r.annotations.is_empty()),
        hold(),
        send(Event::Select(EntryId::AnnotateSelection)),
    ]);
    steps.extend(note('b'));
    steps.extend([
        check("the highlight with its note", |r| {
            r.annotations.len() == 1 && r.annotations[0].note == "b"
        }),
        corner(),
        check("the bookmark", |r| r.bookmarks.len() == 1),
        corner(),
        check("the bookmark removed", |r| r.bookmarks.is_empty()),
        // A write that fails is made again with the next one.
        then(move |_| {
            fs::remove_dir_all(&broken).unwrap();
            fs::write(&broken, "").unwrap();
        }),
        corner(),
        then(move |_| {
            fs::remove_file(&mended).unwrap();
            fs::create_dir(&mended).unwrap();
        }),
    ]);
    // The next save, here the one of the pages turned, writes what the failed one could not.
    steps.extend((0..5).map(|_| send(Event::Page(CycleDir::Next))));
    steps.extend([
        check("the bookmark whose write failed", |r| {
            r.bookmarks.len() == 1
        }),
        send(Event::Select(EntryId::Quit)),
    ]);
    run(&hardware, steps);
}

#[test]
fn unreadable_list_of_books_is_set_aside_and_told() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    fs::write(library.join(".metadata.json"), "").unwrap();
    fs::write(library.join(".metadata.json.bad"), "older").unwrap();
    let status = run(
        &hardware,
        vec![
            until("the message", |seen| {
                seen.context.notices.message()
                    == Some("Liste des livres illisible, gardée dans .metadata.json.bad.1")
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    assert!(status == ExitStatus::Quit);
    assert_eq!(
        fs::read_to_string(library.join(".metadata.json.bad")).unwrap(),
        "older"
    );
    assert!(library.join(".metadata.json.bad.1").exists());
}

/// A PDF left on the reader, listed by an earlier version: resumed at startup, then tapped.
#[test]
fn a_pdf_book_left_on_the_reader_stays_listed_and_says_it_does_not_open() {
    const PDF: &[u8] = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
        2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
        3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]>>endobj\n\
        trailer<</Root 1 0 R>>\n%%EOF\n";
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    fs::write(library.join("book.pdf"), PDF).unwrap();
    let file = FileInfo {
        path: PathBuf::from("book.pdf"),
        kind: "pdf".to_string(),
        size: PDF.len() as u64,
    };
    let mut listed = Library::new(&library).unwrap();
    listed.add_document(Info {
        file: file.clone(),
        reader: Some(ReaderInfo {
            current_page: 3,
            pages_count: 9,
            ..ReaderInfo::default()
        }),
        ..Info::default()
    });
    listed.flush();
    let settings = fs::read_to_string("Settings.toml").unwrap();
    fs::write(
        "Settings.toml",
        format!(
            r#"
resume-in-book = true

[last-book]
library = "{}"
path = "book.pdf"
{settings}"#,
            library.display()
        ),
    )
    .unwrap();
    let status = run(
        &hardware,
        vec![
            then(|seen| assert!(seen.view.is::<Home>(), "resumed in a PDF")),
            send(Event::Open(Box::new(Info {
                file,
                ..Info::default()
            }))),
            then(|seen| {
                assert!(seen.view.is::<Home>(), "opened a PDF");
                assert_eq!(
                    seen.context.notices.message(),
                    Some("Format non pris en charge : PDF.")
                );
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    assert!(status == ExitStatus::Quit);
    assert!(!PathBuf::from("Settings.toml.bad").exists());
    assert_eq!(fs::read(library.join("book.pdf")).unwrap(), PDF);
    let state = Library::new(&library).unwrap();
    let kept = state
        .db
        .values()
        .find(|info| info.file.path == Path::new("book.pdf"));
    let kept = kept
        .expect("still listed")
        .reader
        .as_ref()
        .expect("its state");
    assert_eq!((kept.current_page, kept.pages_count), (3, 9));
}

/// Cuts an EPUB short, as an interrupted copy does: it loses the directory at its end.
fn truncate(path: &Path) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_len(file.metadata().unwrap().len() / 2).unwrap();
}

const DOES_NOT_OPEN: &str = "Impossible d'ouvrir ce livre.";

/// A truncated EPUB, already read.
#[test]
fn a_truncated_epub_says_it_does_not_open_and_keeps_its_state() {
    let (dir, hardware) = reader();
    let file = text_book(&dir).file;
    let path = dir.as_ref().unwrap().join("library").join(&file.path);
    truncate(&path);
    let size = fs::metadata(&path).unwrap().len();
    fails_to_open(&dir, &hardware, FileInfo { size, ..file });
}

/// An HTML file left with nothing in it has no page at all.
#[test]
fn an_empty_html_file_says_it_does_not_open_and_keeps_its_state() {
    let (dir, hardware) = reader();
    File::create(dir.as_ref().unwrap().join("library/book.html")).unwrap();
    let file = FileInfo {
        path: PathBuf::from("book.html"),
        kind: "html".to_string(),
        size: 0,
    };
    fails_to_open(&dir, &hardware, file);
}

/// An EPUB whose archive is whole but whose chapters are all empty, already read.
#[test]
fn an_epub_with_empty_chapters_says_it_does_not_open_and_keeps_its_state() {
    let (dir, hardware) = reader();
    let file = epub_book(&dir, String::new()).file;
    fails_to_open(&dir, &hardware, file);
}

/// Opens `file`, already read, by resuming it at startup then by tapping it: each time the reader
/// says so on the list, resumes nothing at the next startup and keeps the reading state.
fn fails_to_open(dir: &Option<PathBuf>, hardware: &Hardware, file: FileInfo) {
    let library = dir.as_ref().unwrap().join("library");
    let mut listed = Library::new(&library).unwrap();
    listed.add_document(Info {
        file: file.clone(),
        reader: Some(ReaderInfo {
            current_page: 3,
            pages_count: 9,
            bookmarks: [2].into(),
            annotations: vec![Annotation::default()],
            ..ReaderInfo::default()
        }),
        ..Info::default()
    });
    listed.flush();
    let state = || {
        let info = Library::new(&library).unwrap().book(&file.path);
        serde_json::to_value(info.expect("still listed").reader).unwrap()
    };
    let before = state();
    let settings = fs::read_to_string("Settings.toml").unwrap();
    fs::write(
        "Settings.toml",
        format!(
            r#"
resume-in-book = true

[last-book]
library = "{}"
path = "{}"
{settings}"#,
            library.display(),
            file.path.display()
        ),
    )
    .unwrap();

    let failed = || {
        [
            until("the message", |seen| {
                seen.context.notices.message() == Some(DOES_NOT_OPEN)
            }),
            then(|seen| assert!(seen.view.is::<Home>(), "not on the list")),
            send(Event::Select(EntryId::Quit)),
        ]
    };
    let resumes_nothing = || {
        let settings = fs::read_to_string("Settings.toml").unwrap();
        assert!(settings.contains("resume-in-book = false"), "{settings}");
    };
    run(hardware, failed().into());
    assert_eq!(state(), before, "resumed at startup");
    resumes_nothing();

    let tapped = Library::new(&library).unwrap().book(&file.path).unwrap();
    let mut steps = vec![send(Event::Open(Box::new(tapped)))];
    steps.extend(failed());
    run(hardware, steps);
    assert_eq!(state(), before, "tapped");
    resumes_nothing();
}

/// The books `names` in the test library, each listed with its reading state and a thumbnail.
/// Returns the two files of each.
fn read_books(library: &Path, names: &[&str]) -> Vec<[PathBuf; 2]> {
    let mut listed = Library::new(library).unwrap();
    for (size, name) in names.iter().enumerate() {
        let path = library.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "x".repeat(size + 1)).unwrap();
        listed.add_document(Info {
            file: FileInfo {
                path: PathBuf::from(name),
                kind: "epub".to_string(),
                size: size as u64 + 1,
            },
            ..Info::default()
        });
        listed.sync_reader_info(name, &ReaderInfo::default());
    }
    listed.flush();
    let list: serde_json::Value =
        serde_json::from_slice(&fs::read(library.join(".metadata.json")).unwrap()).unwrap();
    names
        .iter()
        .map(|name| {
            let (fp, _) = list
                .as_object()
                .unwrap()
                .iter()
                .find(|(_, info)| info["file"]["path"] == *name)
                .unwrap();
            let state = library.join(".reading-states").join(format!("{fp}.json"));
            let thumbnail = library.join(".thumbnail-cache").join(format!("{fp}.png"));
            fs::write(&thumbnail, "").unwrap();
            [state, thumbnail]
        })
        .collect()
}

fn asked_to_remove() -> Step {
    until("the question before removing", |seen| {
        locate_by_id(seen.view, ViewId::RemoveDialog).is_some()
    })
}

fn question_gone() -> Step {
    until("the question to close", |seen| {
        locate_by_id(seen.view, ViewId::RemoveDialog).is_none()
    })
}

fn remove(name: &str) -> Step {
    send(Event::Select(EntryId::Remove(PathBuf::from(name))))
}

/// What an earlier version put in the trash stays there, out of the list.
#[test]
fn removing_a_book_asks_first_then_erases_it_and_nothing_else() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let Ok([removed, kept]) = <[_; 2]>::try_from(read_books(&library, &["a.epub", "b.epub"]))
    else {
        unreachable!()
    };
    fs::create_dir(library.join(".trash")).unwrap();
    fs::write(library.join(".trash/old.epub"), "trashed").unwrap();
    let file = library.join("a.epub");
    let (still_there, gone) = (file.clone(), file.clone());
    let status = run(
        &hardware,
        vec![
            remove("a.epub"),
            asked_to_remove(),
            then(|seen| {
                let index = locate_by_id(seen.view, ViewId::RemoveDialog).unwrap();
                let dialog = seen.view.child(index).downcast_ref::<Dialog>().unwrap();
                assert_eq!(dialog.lines()[1], "a.epub");
            }),
            send(Event::Cancel),
            question_gone(),
            then(move |_| assert!(still_there.exists(), "removed despite Cancel")),
            remove("a.epub"),
            asked_to_remove(),
            send(Event::Validate),
            question_gone(),
            then(move |seen| {
                assert!(!gone.exists());
                assert!(seen.context.library.book(Path::new("a.epub")).is_none());
            }),
            send(Event::Select(EntryId::Import)),
            then(|seen| {
                let (files, _) = seen
                    .context
                    .library
                    .list(&seen.context.library.home, None, false);
                let names: Vec<_> = files.iter().map(|info| info.file.path.clone()).collect();
                assert_eq!(names, [PathBuf::from("b.epub")]);
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    assert!(status == ExitStatus::Quit);
    assert!(removed.iter().all(|path| !path.exists()), "{removed:?}");
    assert!(kept.iter().all(|path| path.exists()), "{kept:?}");
    assert_eq!(
        fs::read_to_string(library.join(".trash/old.epub")).unwrap(),
        "trashed"
    );
    assert_eq!(fs::read_dir(library.join(".trash")).unwrap().count(), 1);
}

/// Gives back the write permission of a folder, a failed test included: the next one empties it.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(folder: PathBuf) -> ReadOnly {
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
        ReadOnly(folder)
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700)).ok();
    }
}

#[test]
fn a_book_that_cannot_be_removed_stays_listed_and_it_is_said() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let files = read_books(&library, &["sub/a.epub"]).remove(0);
    let _read_only = ReadOnly::new(library.join("sub"));
    let status = run(
        &hardware,
        vec![
            remove("sub/a.epub"),
            asked_to_remove(),
            send(Event::Validate),
            until("the message", |seen| {
                seen.context.notices.message() == Some("Impossible de supprimer a.epub.")
            }),
            then(|seen| assert!(seen.context.library.book(Path::new("sub/a.epub")).is_some())),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    assert!(status == ExitStatus::Quit);
    assert!(library.join("sub/a.epub").exists());
    assert!(files.iter().all(|path| path.exists()), "{files:?}");
}

/// As the supervisor leaves a version it just switched to.
fn start_trial() {
    fs::write(
        ".update",
        "version=2099.1.1\nfrom=2026.12.1\nstate=pending\n",
    )
    .unwrap();
}

/// A version on trial that can't read what the previous one wrote must not start on defaults,
/// which would validate it: it fails, the files left for the version rolled back to.
#[test]
fn on_trial_unreadable_settings_or_list_fail_the_start() {
    for file in ["Settings.toml", "library/.metadata.json"] {
        let (dir, hardware) = reader();
        start_trial();
        let path = dir.as_ref().unwrap().join(file);
        fs::write(&path, "").unwrap();
        let screen = Box::new(Pixmap::new(1264, 1680, 1));
        let mut platform = TestPlatform {
            screen: Some(screen),
            hardware,
            steps: [send(Event::Select(EntryId::Quit))].into(),
            step_started: Instant::now(),
        };
        let Err(error) = app::run(&mut platform) else {
            panic!("{file}: started")
        };
        // The default settings would fail too on this machine, for another reason.
        assert!(format!("{error:#}").contains("on trial"), "{error:#}");
        assert_eq!(fs::read(&path).unwrap(), b"", "{file} was replaced");
        assert!(
            !PathBuf::from(format!("{}.bad", path.display())).exists(),
            "{file} was moved"
        );
        assert!(
            fs::read_to_string(".update")
                .unwrap()
                .contains("state=pending"),
            "{file}: validated"
        );
        fs::remove_file(".update").unwrap();
    }
}

#[test]
fn on_trial_an_unreadable_reading_state_stays_in_place() {
    let (dir, hardware) = reader();
    start_trial();
    let states = dir.as_ref().unwrap().join("library/.reading-states");
    fs::create_dir(&states).unwrap();
    let state = states.join("0000000000000001.json");
    fs::write(&state, "{").unwrap();
    run(&hardware, vec![send(Event::Select(EntryId::Quit))]);
    assert_eq!(fs::read_to_string(&state).unwrap(), "{");
    assert!(!states.join("0000000000000001.json.bad").exists());
}

/// The state stays as it is during the trial, then the reading held back is saved beside it.
#[test]
fn a_reading_held_back_by_a_trial_is_saved_once_validated() {
    let (dir, _) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let fp = "0000000000000001";
    let states = library.join(".reading-states");
    let state = states.join(format!("{fp}.json"));
    let mut lib = Library::new(&library).unwrap();
    lib.db.insert(
        fp.parse().unwrap(),
        Info {
            file: FileInfo {
                path: "a".into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    lib.paths.insert("a".into(), fp.parse().unwrap());
    lib.has_db_changed = true;
    lib.flush();
    fs::write(&state, "{").unwrap();
    start_trial();
    let mut lib = Library::new(&library).unwrap();
    lib.sync_reader_info(
        "a",
        &ReaderInfo {
            current_page: 7,
            ..Default::default()
        },
    );
    lib.flush();
    assert_eq!(fs::read_to_string(&state).unwrap(), "{");
    fs::remove_file(".update").unwrap();
    lib.flush();
    assert_eq!(
        fs::read_to_string(states.join(format!("{fp}.json.bad"))).unwrap(),
        "{"
    );
    assert!(fs::read_to_string(&state)
        .unwrap()
        .contains("\"currentPage\": 7"));
}

/// What the fake reader-hub serves and has received.
#[derive(Default)]
struct Server {
    reply: serde_json::Value,
    /// Requests are received, not answered.
    hold: bool,
    requests: Vec<serde_json::Value>,
}

/// A reader-hub on this computer: its address, and what it serves.
#[derive(Clone)]
struct ReaderHub {
    url: String,
    server: Arc<(Mutex<Server>, Condvar)>,
}

impl ReaderHub {
    /// Adds `[reader-hub]` to the settings, its library the test's one.
    fn start(library: &Path, reply: serde_json::Value) -> ReaderHub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let hub = ReaderHub {
            url: format!("http://{}", listener.local_addr().unwrap()),
            server: Arc::default(),
        };
        hub.server.0.lock().unwrap().reply = reply;
        let server = hub.server.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                serve(stream.unwrap(), &server);
            }
        });
        let mut settings = File::options().append(true).open("Settings.toml").unwrap();
        write!(
            settings,
            "\n[reader-hub]\nurl = \"{}\"\ntoken = \"t\"\nlibrary-path = \"{}\"\n",
            hub.url,
            library.display()
        )
        .unwrap();
        hub
    }

    fn requests(&self) -> usize {
        self.server.0.lock().unwrap().requests.len()
    }

    /// Holds the requests to come, to be answered with `reply`.
    fn hold(&self, reply: serde_json::Value) {
        let mut server = self.server.0.lock().unwrap();
        server.reply = reply;
        server.hold = true;
    }

    fn release(&self) {
        self.server.0.lock().unwrap().hold = false;
        self.server.1.notify_all();
    }

    /// The positions received: (base revision, fraction).
    fn positions(&self) -> Vec<(i64, f64)> {
        let server = self.server.0.lock().unwrap();
        server
            .requests
            .iter()
            .flat_map(|r| r["updates"].as_array().unwrap())
            .filter(|u| u["kind"] == "set_position")
            .map(|u| {
                (
                    u["base_rev"].as_i64().unwrap(),
                    u["position"]["fraction"].as_f64().unwrap(),
                )
            })
            .collect()
    }
}

/// One request per connection: anything but a sync is not found.
fn serve(stream: TcpStream, server: &(Mutex<Server>, Condvar)) {
    let mut reader = BufReader::new(stream);
    let (mut head, mut length) = (String::new(), 0);
    reader.read_line(&mut head).unwrap();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        let line = line.to_ascii_lowercase();
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let (status, reply) = if head.starts_with("POST /api/v1/sync ") {
        let mut state = server.0.lock().unwrap();
        state.requests.push(serde_json::from_slice(&body).unwrap());
        while state.hold {
            state = server.1.wait(state).unwrap();
        }
        ("200 OK", state.reply.to_string())
    } else {
        ("404 Not Found", String::new())
    };
    write!(
        reader.get_mut(),
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    )
    .ok();
}

const SYNCED_BOOK: &str = "d-v1.epub";

/// reader-hub's reply about its one book, "d".
fn manifest(status: &str, fraction: f64, revision: i64) -> serde_json::Value {
    serde_json::json!({
        "libraries": [], "tokens": {}, "count": 1, "complete": true,
        "documents": [{
            "id": "d", "source": "s", "title": "D", "site": "", "lang": "en",
            "description": "", "authors": [], "labels": [],
            "added_at": "2026-11-01T10:00:00Z", "file": "v1", "file_size": 1, "ranks": {},
            "state": {
                "cycle": 1, "status": status, "position_rev": revision,
                "position_write_id": "other",
                "position": {
                    "format": 1, "file": "v1", "spine": 0, "fraction": fraction,
                    "approximate": true
                }
            }
        }]
    })
}

/// reader-hub with a long book never read, on the reader already.
fn never_read_book(dir: &Option<PathBuf>) -> ReaderHub {
    let library = dir.as_ref().unwrap().join("library");
    text_book(dir);
    fs::rename(library.join("book.epub"), library.join(SYNCED_BOOK)).unwrap();
    ReaderHub::start(&library, manifest("unread", 0.0, 0))
}

/// Listed by reader-hub's reply: the import at startup lists the file before it, as a book the
/// sync does not know by the name "d".
fn listed() -> Step {
    until("the book listed by reader-hub", |seen| {
        let book = seen.context.library.book(Path::new(SYNCED_BOOK));
        book.is_some_and(|book| book.identifier == "d")
    })
}

fn open_listed() -> Step {
    Step::SendSeen(Box::new(|seen| {
        let book = seen.context.library.book(Path::new(SYNCED_BOOK));
        Event::Open(Box::new(book.unwrap()))
    }))
}

/// Syncs by hand, the request held: reader-hub answers `reply` once released.
fn sync_held(hub: &ReaderHub, reply: serde_json::Value) -> [Step; 3] {
    let before = Rc::new(Cell::new(0));
    let (hub, seen_before, held) = (hub.clone(), before.clone(), hub.clone());
    [
        then(move |_| {
            seen_before.set(hub.requests());
            hub.hold(reply.clone());
        }),
        send(Event::Select(EntryId::ReaderHubSync)),
        until("the request held", move |_| held.requests() > before.get()),
    ]
}

/// Leaves the book and waits for the sync that follows.
fn close_and_sync(hub: &ReaderHub) -> [Step; 3] {
    let before = Rc::new(Cell::new(0));
    let (hub, seen_before, synced) = (hub.clone(), before.clone(), hub.clone());
    [
        then(move |_| seen_before.set(hub.requests())),
        device(DeviceEvent::Button {
            time: 0.0,
            code: ButtonCode::Home,
            status: ButtonStatus::Pressed,
        }),
        until("the sync that follows the closing", move |seen| {
            seen.page().is_none() && synced.requests() > before.get()
        }),
    ]
}

/// The library holds the position received, far from the first page.
fn position_applied() -> Step {
    until("the position received in the library", |seen| {
        let book = seen.context.library.book(Path::new(SYNCED_BOOK));
        book.and_then(|book| book.reader)
            .is_some_and(|reader| reader.current_page > 1000)
    })
}

/// Lets the held request be answered, and returns once the sync has dealt with the reply.
fn answered(hub: &ReaderHub, library: &Path) {
    let before = last_sync(library);
    hub.release();
    let started = Instant::now();
    while last_sync(library) == before {
        assert!(started.elapsed() < STEP_LIMIT, "the reply is not handled");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Revision 3 was never on screen: citing it would replace it with the start.
fn assert_start_not_sent_over_it(hub: &ReaderHub) {
    let positions = hub.positions();
    assert!(
        positions.iter().all(|&(base, _)| base == 0),
        "{positions:?}"
    );
}

/// A sync ended, and saved its state, since this step was made.
fn sync_ended(library: &Path) -> Step {
    let before = last_sync(library);
    let library = library.to_path_buf();
    until("the end of the sync", move |_| {
        last_sync(&library) != before
    })
}

/// When the sync last ended, as the client state tells.
fn last_sync(library: &Path) -> serde_json::Value {
    fs::read(library.join(".reader-hub-state.json"))
        .ok()
        .and_then(|state| serde_json::from_slice::<serde_json::Value>(&state).ok())
        .map(|state| state["last_sync"]["at"].clone())
        .unwrap_or_default()
}

#[test]
fn a_reply_arriving_while_a_book_opens_is_not_overwritten_by_its_old_position() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let hub = never_read_book(&dir);
    // The loading timer is drawn inside the opening of the book: the reply arrives then, and
    // the opening goes on once the sync has dealt with it.
    let timer = plato_core::view::loading::draw_timer(&mut Pixmap::new(1264, 1680, 1));
    let armed = Rc::new(Cell::new(false));
    let mut screen = BlankScreen::new(Rc::default());
    let (server, opening) = (hub.clone(), armed.clone());
    screen.on_update = Box::new(move |rect| {
        if *rect != timer || !opening.replace(false) {
            return;
        }
        answered(&server, &library);
    });

    let mut steps = vec![listed()];
    steps.extend(sync_held(&hub, manifest("reading", 0.5, 3)));
    steps.extend([
        then(move |_| armed.set(true)),
        open_listed(),
        until("the question about the position received", |seen| {
            seen.question().is_some()
        }),
    ]);
    steps.extend(close_and_sync(&hub));
    steps.extend([position_applied(), send(Event::Select(EntryId::Quit))]);
    run_on(Box::new(screen), &hardware, steps);

    assert_start_not_sent_over_it(&hub);
}

#[test]
fn a_reply_arriving_while_a_book_reopens_at_startup_is_not_overwritten() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let hub = never_read_book(&dir);
    let mut steps = vec![listed(), open_listed()];
    steps.extend([
        until("the book", |seen| seen.page().is_some()),
        // The worker outlives this run, and must not write its state over the next one's.
        sync_ended(&library),
        // Quitting from the book: it reopens at the next start.
        send(Event::Select(EntryId::Quit)),
    ]);
    run(&hardware, steps);

    hub.hold(manifest("reading", 0.5, 3));
    let server = hub.clone();
    *hardware.on_battery.borrow_mut() = Some(Box::new(move || answered(&server, &library)));
    let mut steps = vec![until("the book", |seen| seen.page().is_some())];
    steps.extend(close_and_sync(&hub));
    steps.push(send(Event::Select(EntryId::Quit)));
    run(&hardware, steps);

    assert_start_not_sent_over_it(&hub);
}

#[test]
fn a_book_that_fails_to_open_is_not_left_declared_open() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    never_read_book(&dir);
    let damaged = library.join(SYNCED_BOOK);
    run(
        &hardware,
        vec![
            listed(),
            then(move |_| fs::write(&damaged, "not an EPUB").unwrap()),
            open_listed(),
            then(|seen| {
                assert!(seen.page().is_none(), "the book opened");
                assert!(!plato_core::reader_hub::ui::book_open(seen.context));
            }),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

#[test]
fn a_truncated_book_sends_nothing_to_reader_hub() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    let hub = never_read_book(&dir);
    let damaged = library.join(SYNCED_BOOK);
    let (server, synced) = (hub.clone(), hub.clone());
    let before = Rc::new(Cell::new(0));
    let seen_before = before.clone();
    run(
        &hardware,
        vec![
            listed(),
            then(move |_| truncate(&damaged)),
            open_listed(),
            until("the message", |seen| {
                seen.context.notices.message() == Some(DOES_NOT_OPEN)
            }),
            then(move |_| seen_before.set(server.requests())),
            send(Event::Select(EntryId::ReaderHubSync)),
            until("the sync", move |_| synced.requests() > before.get()),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    let server = hub.server.0.lock().unwrap();
    for request in &server.requests {
        assert_eq!(request["updates"], serde_json::json!([]), "{request}");
    }
}

#[test]
fn a_tap_handled_after_a_reply_was_applied_opens_the_position_received() {
    let (dir, hardware) = reader();
    let hub = never_read_book(&dir);
    // What the home view held when tapped, before the reply.
    let tapped: Rc<RefCell<Option<Info>>> = Rc::default();
    let (seen_tapped, sent_tapped) = (tapped.clone(), tapped.clone());
    let server = hub.clone();
    let mut steps = vec![
        listed(),
        then(move |seen| {
            *seen_tapped.borrow_mut() = seen.context.library.book(Path::new(SYNCED_BOOK));
            server.hold(manifest("reading", 0.5, 3));
            server.release();
        }),
        send(Event::Select(EntryId::ReaderHubSync)),
        position_applied(),
        Step::SendSeen(Box::new(move |_| {
            Event::Open(Box::new(sent_tapped.borrow_mut().take().unwrap()))
        })),
        then(|seen| {
            // Half of the book, far from the first page.
            assert!(seen.page().unwrap() > 1000, "not the page received");
        }),
    ];
    steps.extend(close_and_sync(&hub));
    steps.push(send(Event::Select(EntryId::Quit)));
    run(&hardware, steps);

    assert_start_not_sent_over_it(&hub);
}

/// reader-hub's reply listing, for each collection, its group and its documents.
fn collections(libraries: &[(&str, &str, &[&str])]) -> serde_json::Value {
    let mut reply = manifest("unread", 0.0, 0);
    let doc = reply["documents"][0].take();
    let mut documents = Vec::new();
    for (name, _, ids) in libraries {
        for id in *ids {
            let mut doc = doc.clone();
            doc["id"] = (*id).into();
            doc["title"] = id.to_uppercase().into();
            doc["ranks"] = serde_json::json!({ *name: 1 });
            documents.push(doc);
        }
    }
    reply["libraries"] = libraries
        .iter()
        .map(|(name, group, _)| {
            serde_json::json!({"id": name, "name": name, "group": group, "sources": [],
                "labels": [], "status": "unread", "sort": []})
        })
        .collect();
    reply["groups"] = serde_json::json!([{"id": "g", "name": "G"}]);
    reply["count"] = documents.len().into();
    reply["documents"] = documents.into();
    reply
}

fn shows(what: &'static str, titles: &'static [&str]) -> Step {
    until(what, move |seen| {
        let home = seen.view.downcast_ref::<Home>();
        home.is_some_and(|home| {
            let mut shown: Vec<_> = home.visible_books().iter().map(|b| &b.title).collect();
            shown.sort();
            shown == titles
        })
    })
}

#[test]
fn a_collection_gone_after_a_sync_gives_way_to_its_group_then_to_everything() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    text_book(&dir);
    for name in ["a-v1.epub", "b-v1.epub", "c-v1.epub"] {
        fs::copy(library.join("book.epub"), library.join(name)).unwrap();
    }
    fs::remove_file(library.join("book.epub")).unwrap();
    let all: &[(&str, &str, &[&str])] =
        &[("A", "g", &["a"]), ("B", "g", &["b"]), ("C", "", &["c"])];
    let hub = ReaderHub::start(&library, collections(all));
    let answer = |reply: serde_json::Value| {
        let hub = hub.clone();
        then(move |_| hub.server.0.lock().unwrap().reply = reply.clone())
    };

    run(
        &hardware,
        vec![
            shows("everything", &["A", "B", "C"]),
            send(Event::SelectDirectory(library.join("G/A"))),
            shows("the collection", &["A"]),
            answer(collections(&all[1..])),
            send(Event::Select(EntryId::ReaderHubSync)),
            shows("the group of the collection gone", &["B"]),
            answer(collections(&all[2..])),
            send(Event::Select(EntryId::ReaderHubSync)),
            shows("everything, the group gone", &["C"]),
            send(Event::Select(EntryId::Quit)),
        ],
    );
}

#[test]
fn the_collection_chosen_is_shown_again_after_a_restart() {
    let (dir, hardware) = reader();
    let library = dir.as_ref().unwrap().join("library");
    text_book(&dir);
    for name in ["a-v1.epub", "c-v1.epub"] {
        fs::copy(library.join("book.epub"), library.join(name)).unwrap();
    }
    fs::remove_file(library.join("book.epub")).unwrap();
    let reply = collections(&[("A", "g", &["a"]), ("C", "", &["c"])]);
    let hub = ReaderHub::start(&library, reply);
    let synced = || {
        let group = library.join("G");
        until("the manifest", move |seen| {
            let library = &seen.context.library;
            library.list(&library.home, None, true).1.contains(&group)
        })
    };

    // Kept as soon as it is chosen: a power cut saves nothing on its way out.
    let kept = library.join(".current-directory");
    run(
        &hardware,
        vec![
            shows("everything", &["A", "C"]),
            send(Event::ToggleSelectDirectory(library.join("G/A"))),
            shows("the collection", &["A"]),
            then(move |_| assert_eq!(fs::read_to_string(&kept).unwrap(), "G/A")),
            sync_ended(&library),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    run(
        &hardware,
        vec![
            shows("the collection after a restart", &["A"]),
            // Its last save would bring back the state file removed below.
            sync_ended(&library),
            send(Event::Select(EntryId::Quit)),
        ],
    );

    // Without a cached manifest there is no collection to show, and the choice outlives it.
    fs::remove_file(library.join(".reader-hub-state.json")).unwrap();
    run(
        &hardware,
        vec![
            synced(),
            shows("everything, without a manifest", &["A", "C"]),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    run(
        &hardware,
        vec![
            shows("the collection once the manifest is back", &["A"]),
            // Up across the shelf, back to everything.
            send(Event::Gesture(GestureEvent::Arrow {
                dir: Dir::North,
                start: Point::new(600, 1200),
                end: Point::new(600, 800),
            })),
            shows("everything again", &["A", "C"]),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    run(
        &hardware,
        vec![
            synced(),
            shows("everything after a restart", &["A", "C"]),
            send(Event::Select(EntryId::Quit)),
        ],
    );
    drop(hub);
}
