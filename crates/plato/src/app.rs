use crate::platform::Platform;
use plato_core::anyhow::{format_err, Context as ResultExt, Error};
use plato_core::clock;
use plato_core::context::Context;
use plato_core::device::{Orientation, CURRENT_DEVICE};
use plato_core::document::sys_info_as_html;
use plato_core::font::Fonts;
use plato_core::framebuffer::{Framebuffer, UpdateMode};
use plato_core::geom::{DiagDir, Rectangle, Region};
use plato_core::gesture::GestureEvent;
use plato_core::helpers::save_toml;
use plato_core::input::{button_scheme_event, display_rotate_event};
use plato_core::input::{
    ButtonCode, ButtonStatus, DeviceEvent, PowerSource, VAL_PRESS, VAL_RELEASE,
};
use plato_core::jiff::SignedDuration;
use plato_core::library::Library;
use plato_core::reader_hub::{ui as reader_hub, worker::Notice};
use plato_core::settings::{
    load_settings, ButtonScheme, IntermKind, LastBook, RotationLock, INTERNAL_CARD_ROOT,
    SETTINGS_PATH,
};
use plato_core::sleep::{NetUp, Sleep, Stage};
use plato_core::view::common::{
    locate, locate_by_id, overlapping_rectangle, transfer_notifications,
};
use plato_core::view::common::{toggle_input_history_menu, toggle_keyboard_layout_menu};
use plato_core::view::dialog::Dialog;
use plato_core::view::dictionary::Dictionary as DictionaryApp;
use plato_core::view::frontlight::FrontlightWindow;
use plato_core::view::home::Home;
use plato_core::view::image_viewer::ImageViewer;
use plato_core::view::intermission::Intermission;
use plato_core::view::menu::Menu;
use plato_core::view::notification::{self, wifi_connected, Band, Notification};
use plato_core::view::reader::Reader;
use plato_core::view::rotation_values::RotationValues;
use plato_core::view::touch_events::TouchEvents;
use plato_core::view::{handle_event, process_render_queue, wait_for_all};
use plato_core::view::{AppCmd, EntryId, Event, RenderData, RenderQueue, UpdateData, View, ViewId};
use plato_core::wifi::{Action, Radio, WifiManager};
use plato_core::wifi_events::{self, RadioWatch};
use signal_hook::consts::SIGUSR1;
use signal_hook::iterator::Signals;
use std::collections::VecDeque;
use std::env;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub const APP_NAME: &str = "Plato";

const BATTERY_REFRESH_INTERVAL: Duration = Duration::from_secs(299);
/// A version on trial after an update validates itself once its first screen has been up this
/// long.
const UPDATE_TRIAL: Duration = Duration::from_secs(30);
const AUTO_SUSPEND_REFRESH_INTERVAL: Duration = Duration::from_secs(60);

struct Task {
    id: TaskId,
    _chan: Receiver<()>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum TaskId {
    CheckBattery,
}

struct HistoryItem {
    view: Box<dyn View>,
    rotation: i8,
    dithered: bool,
}

/// Also the action to carry out for the Wi-Fi manager's start.
fn build_context(
    platform: &mut dyn Platform,
    fb: Box<dyn Framebuffer>,
) -> Result<(Context, Option<Action>), Error> {
    let rtc = platform.rtc();
    let (mut settings, settings_notice) = load_settings(Path::new(SETTINGS_PATH))?;

    reader_hub::declare_library(&mut settings);
    if settings.libraries.is_empty() {
        return Err(format_err!("no libraries found"));
    }

    if settings.selected_library >= settings.libraries.len() {
        settings.selected_library = 0;
    }

    // Run before any book can resume or a layout worker can start, including
    // on the fresh launch after USB sharing.
    let executable = env::current_exe()
        .ok()
        .or_else(|| env::args_os().next().map(Into::into));
    if let Err(error) = crate::cache_invalidation::check(
        executable.as_deref(),
        Path::new(INTERNAL_CARD_ROOT),
        &settings.libraries,
    ) {
        eprintln!("Can't invalidate layout cache: {error:#}");
    }

    let library_settings = &settings.libraries[settings.selected_library];
    let library = Library::new(&library_settings.path)?;

    let library = if let Some((index, last)) = settings
        .last_book
        .as_ref()
        .filter(|_| settings.resume_reading && settings.resume_in_book)
        .and_then(|last| {
            settings
                .libraries
                .iter()
                .position(|lib| lib.path == last.library)
                .filter(|&index| index != settings.selected_library)
                .map(|index| (index, last))
        }) {
        let target = &settings.libraries[index];
        // A removable library may be unavailable. Keep the selected library
        // unless the previous book is still present and can be resumed.
        if target.path.is_dir() {
            match Library::new(&target.path) {
                Ok(previous) if previous.resume_book(&last.path).is_some() => {
                    settings.selected_library = index;
                    previous
                }
                _ => library,
            }
        } else {
            library
        }
    } else {
        library
    };

    let fonts = Fonts::load().context("can't load fonts")?;

    let battery = platform.battery()?;

    let frontlight = platform.frontlight(settings.frontlight_levels)?;

    let radio = platform.read_radio().unwrap_or(Radio::Off);
    let (wifi, action) = WifiManager::from_settings(&settings, radio, Instant::now());
    let mut context = Context::new(fb, rtc, library, settings, fonts, battery, frontlight, wifi);
    context.ssh = platform.ssh();
    if let Some(text) = settings_notice {
        context.notices.push(text);
    }
    Ok((context, action))
}

fn schedule_task(
    id: TaskId,
    event: Event,
    delay: Duration,
    hub: &Sender<Event>,
    tasks: &mut Vec<Task>,
) {
    let (ty, ry) = mpsc::channel();
    let hub2 = hub.clone();
    tasks.retain(|task| task.id != id);
    tasks.push(Task { id, _chan: ry });
    thread::spawn(move || {
        thread::sleep(delay);
        if ty.send(()).is_ok() {
            hub2.send(event).ok();
        }
    });
}

fn wake(
    sleep: &mut Sleep,
    view: &mut dyn View,
    platform: &mut dyn Platform,
    hub: &Sender<Event>,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    let action = sleep.wake(view, hub, rq, context);
    apply_wifi(action, "wake-up", platform, hub, context);
}

/// On the Sage, the power-off screen stayed half drawn even though the driver's wait had succeeded.
/// KOReader also leaves one second before it cuts the power.
const POWER_OFF_DELAY: Duration = Duration::from_secs(1);

fn power_off(
    view: &mut dyn View,
    history: &mut Vec<HistoryItem>,
    updating: &mut Vec<UpdateData>,
    context: &mut Context,
) {
    let (tx, _rx) = mpsc::channel();
    view.handle_event(
        &Event::Back,
        &tx,
        &mut VecDeque::new(),
        &mut RenderQueue::new(),
        context,
    );
    while let Some(mut item) = history.pop() {
        item.view.handle_event(
            &Event::Back,
            &tx,
            &mut VecDeque::new(),
            &mut RenderQueue::new(),
            context,
        );
    }
    let interm = Intermission::new(context.fb.rect(), IntermKind::PowerOff, context);
    wait_for_all(updating, context);
    interm.render(context.fb.as_mut(), *interm.rect(), &mut context.fonts);
    // The launcher cuts the power as soon as the application exits: a refresh still going on would
    // stay half drawn.
    let start = Instant::now();
    context
        .fb
        .update(interm.rect(), UpdateMode::Full)
        .and_then(|token| context.fb.wait(token))
        .map_err(|e| eprintln!("Can't show the power-off screen: {:#}.", e))
        .ok();
    println!(
        "Power-off screen: waited {} ms, then {} ms more.",
        start.elapsed().as_millis(),
        POWER_OFF_DELAY.as_millis()
    );
    thread::sleep(POWER_OFF_DELAY);
}

/// Carries out what the Wi-Fi manager decided, and logs it with its `reason`. The manager's
/// state is updated at once; the Kobo's scripts run later, in order, on their own thread.
fn apply_wifi(
    action: Option<Action>,
    reason: &str,
    platform: &mut dyn Platform,
    hub: &Sender<Event>,
    context: &mut Context,
) {
    let Some(action) = action else { return };
    wifi_events::announce(action, reason, context);
    platform.apply_wifi(action, hub);
}

#[derive(PartialEq)]
pub enum ExitStatus {
    Quit,
    Restart,
    Share,
    Reboot,
    PowerOff,
}

pub fn run(platform: &mut dyn Platform) -> Result<ExitStatus, Error> {
    let mut inactive_since = Instant::now();
    // Set while a MediaTek Kobo waits for its cable to go before sleeping.
    let mut suspend_deferred = false;
    let mut exit_status = ExitStatus::Quit;

    let fb = platform.framebuffer()?;

    let (mut context, wifi_action) = build_context(platform, fb).context("can't build context")?;

    context.plugged = context.battery.status().is_ok_and(|v| v[0].is_wired());

    let usb_result = env::var("PLATO_USB_RESULT").unwrap_or_default();
    let import = if usb_result == "done" {
        context.settings.import.unshare_trigger
    } else {
        context.settings.import.startup_trigger
    };
    if import {
        context.batch_import();
    }
    context.load_dictionaries();
    context.load_keyboard_layouts();

    let (tx, rx) = mpsc::channel();
    let raw_sender = platform.start_inputs(&context, &tx);

    let tx4 = tx.clone();
    thread::spawn(move || loop {
        thread::sleep(plato_core::view::wall_clock::until_next_minute());
        tx4.send(Event::ClockTick).ok();
    });

    let tx5 = tx.clone();
    thread::spawn(move || loop {
        thread::sleep(BATTERY_REFRESH_INTERVAL);
        tx5.send(Event::BatteryTick).ok();
    });

    if context.settings.auto_suspend > 0.0 {
        let tx6 = tx.clone();
        thread::spawn(move || loop {
            thread::sleep(AUTO_SUSPEND_REFRESH_INTERVAL);
            tx6.send(Event::MightSuspend).ok();
        });
    }

    context.fb.set_inverted(context.settings.inverted);

    apply_wifi(wifi_action, "start", platform, &tx, &mut context);
    if let Some(ssh) = &context.ssh {
        ssh.repair(&tx);
    }
    let mut radio_watch = RadioWatch::new(context.wifi.radio(), tx.clone());

    if context.settings.frontlight {
        let levels = context.settings.frontlight_levels;
        context.frontlight.set_warmth(levels.warmth);
        context.frontlight.set_intensity(levels.intensity);
    } else {
        context.frontlight.set_intensity(0.0);
        context.frontlight.set_warmth(0.0);
    }

    let mut tasks: Vec<Task> = Vec::new();
    let sleep_delays = platform.sleep_delays();
    let mut sleep = Sleep::new(sleep_delays);
    let mut history: Vec<HistoryItem> = Vec::new();
    let startup_book = if context.settings.resume_reading && context.settings.resume_in_book {
        context
            .settings
            .last_book
            .as_ref()
            .filter(|last| last.library == context.library.home)
            .and_then(|last| context.library.resume_book(&last.path))
    } else {
        None
    };
    context.settings.resume_in_book = false;

    let mut rq = RenderQueue::new();
    let mut updating = Vec::new();
    if startup_book.is_some() {
        if !context.fb.starts_with_screen_content() {
            // The loading timer is sent with what surrounds it in memory.
            context.fb.clear(plato_core::color::WHITE);
        }
        let mut splash =
            plato_core::view::filler::Filler::new(context.fb.rect(), plato_core::color::WHITE);
        let notif = Notification::new(
            "Reprise de la lecture…".to_string(),
            Band::Bottom,
            &mut context,
        );
        rq.add(RenderData::new(notif.id(), *notif.rect(), UpdateMode::Gui));
        splash.children_mut().push(Box::new(notif));
        process_render_queue(&splash, &mut rq, &mut context, &mut updating);
        wait_for_all(&mut updating, &mut context);
    }
    reader_hub::start(&mut context, &tx);
    // Its first sync may be answered before the book's `Open` is handled.
    if let Some(book) = &startup_book {
        reader_hub::opened(&mut context, &book.file.path);
    }
    let mut view: Box<dyn View> =
        Box::new(Home::new(context.fb.rect(), &tx, &mut rq, &mut context)?);
    if startup_book.is_some() {
        // Keep the library as the Back destination without drawing it on startup.
        rq.clear();
    }

    println!("\n\n{} is running on {}.", APP_NAME, CURRENT_DEVICE.model);
    println!(
        "The framebuffer resolution is {} by {}.",
        context.fb.rect().width(),
        context.fb.rect().height()
    );

    let mut bus = VecDeque::with_capacity(4);

    schedule_task(
        TaskId::CheckBattery,
        Event::CheckBattery,
        BATTERY_REFRESH_INTERVAL,
        &tx,
        &mut tasks,
    );
    tx.send(Event::WakeUp).ok();
    if usb_result == "failed" {
        tx.send(Event::Notify(
            "Impossible de démarrer le lecteur USB. Voir info.log.".to_string(),
        ))
        .ok();
    }
    if let Some(message) = reader_hub::rolled_back() {
        tx.send(Event::Notify(message)).ok();
    }
    // Rolled back by the supervisor unless validated: 30 s after the first screen, which also
    // covers the first automatic sync, or at once on a voluntary exit or sleep.
    let trial = reader_hub::trial();
    let mut trial_timer = trial.clone();
    if option_env!("READER_KOBO_TEST_CRASH").is_some() {
        // A test build only (doc/BUILD.md): exercises the rollback of an update.
        eprintln!("READER_KOBO_TEST_CRASH: exiting before the first screen.");
        std::process::exit(1);
    }

    let mut next_event = startup_book.map(|book| Event::Open(Box::new(book)));
    let mut signals = Signals::new([SIGUSR1]).context("can't listen for SIGUSR1")?;
    let hub = tx.clone();
    thread::spawn(move || {
        for _ in signals.forever() {
            println!("Restart asked from outside (SIGUSR1).");
            hub.send(Event::Select(EntryId::Restart)).ok();
        }
    });
    // The radio check runs once the previous event is fully handled, whichever way its arm ended.
    let mut signal_logged = matches!(context.wifi.radio(), Radio::Connected(_));
    if signal_logged {
        platform.log_signal();
    }
    while let Some(evt) = next_event.take().or_else(|| {
        if radio_watch.changed(context.wifi.radio()) {
            let connected = matches!(context.wifi.radio(), Radio::Connected(_));
            if connected && !signal_logged {
                platform.log_signal();
            }
            signal_logged = connected;
            return Some(Event::WifiChanged);
        }
        platform.next_event(&rx, view.as_ref(), sleep.stage(), &mut context)
    }) {
        reader_hub::on_app_event(&evt, view.as_mut(), &tx, &mut rq, &mut context);
        match evt {
            Event::Device(de) => {
                match de {
                    DeviceEvent::Button {
                        code: ButtonCode::Power,
                        status: ButtonStatus::Released,
                        ..
                    } => {
                        if context.shared || context.covered {
                            continue;
                        }

                        if sleep.stage().is_some() {
                            wake(
                                &mut sleep,
                                view.as_mut(),
                                platform,
                                &tx,
                                &mut rq,
                                &mut context,
                            );
                        } else {
                            sleep.fall_asleep(
                                view.as_mut(),
                                history.iter_mut().map(|item| &mut item.view),
                                &tx,
                                &mut bus,
                                &mut rq,
                                &mut context,
                            );
                        }
                    }
                    DeviceEvent::Button {
                        code: ButtonCode::Light,
                        status: ButtonStatus::Pressed,
                        ..
                    } => {
                        tx.send(Event::ToggleFrontlight).ok();
                    }
                    DeviceEvent::CoverOn => {
                        if context.covered {
                            continue;
                        }

                        context.covered = true;

                        if !context.settings.sleep_cover
                            || context.shared
                            || sleep.stage().is_some()
                        {
                            continue;
                        }

                        sleep.fall_asleep(
                            view.as_mut(),
                            history.iter_mut().map(|item| &mut item.view),
                            &tx,
                            &mut bus,
                            &mut rq,
                            &mut context,
                        );
                    }
                    DeviceEvent::CoverOff => {
                        if !context.covered {
                            continue;
                        }

                        context.covered = false;

                        if context.shared || !context.settings.sleep_cover {
                            continue;
                        }

                        if sleep.stage().is_some() {
                            wake(
                                &mut sleep,
                                view.as_mut(),
                                platform,
                                &tx,
                                &mut rq,
                                &mut context,
                            );
                        }
                    }
                    DeviceEvent::NetUp => {
                        if !sleep.hears_net_up(reader_hub::configured(&context)) {
                            continue;
                        }
                        wifi_events::net_up(&mut context);
                        // Both udhcpc and the Wi-Fi poll report the connection.
                        let reach = sleep.net_up_reach(context.online);
                        if reach == NetUp::Nobody {
                            continue;
                        }
                        context.online = true;
                        reader_hub::net_up(&context);
                        if reach == NetUp::Worker || reader_hub::awaits_untold_sync(&context) {
                            continue;
                        }
                        let essid = platform.essid();
                        context.notices.push(wifi_connected(&essid));
                    }
                    DeviceEvent::Plug(power_source) => {
                        if context.plugged {
                            continue;
                        }

                        context.plugged = true;

                        tasks.retain(|task| task.id != TaskId::CheckBattery);

                        if context.covered {
                            continue;
                        }

                        match power_source {
                            PowerSource::Wall => {
                                if sleep.stage() == Some(Stage::Suspending) {
                                    continue;
                                }
                            }
                            PowerSource::Host => {
                                if sleep.stage().is_some() {
                                    wake(
                                        &mut sleep,
                                        view.as_mut(),
                                        platform,
                                        &tx,
                                        &mut rq,
                                        &mut context,
                                    );
                                }

                                if context.settings.auto_share {
                                    tx.send(Event::PrepareShare).ok();
                                } else {
                                    let dialog = Dialog::new(
                                        ViewId::ShareDialog,
                                        Some(Event::PrepareShare),
                                        "Activer le lecteur USB ?".to_string(),
                                        &mut context,
                                    );
                                    rq.add(RenderData::new(
                                        dialog.id(),
                                        *dialog.rect(),
                                        UpdateMode::Gui,
                                    ));
                                    view.children_mut().push(Box::new(dialog) as Box<dyn View>);
                                }

                                inactive_since = Instant::now();
                            }
                        }

                        tx.send(Event::BatteryTick).ok();
                    }
                    DeviceEvent::Unplug(..) => {
                        if !context.plugged {
                            continue;
                        }

                        context.plugged = false;
                        schedule_task(
                            TaskId::CheckBattery,
                            Event::CheckBattery,
                            BATTERY_REFRESH_INTERVAL,
                            &tx,
                            &mut tasks,
                        );
                        if sleep.stage() == Some(Stage::Suspending) {
                            if suspend_deferred {
                                tx.send(Event::Suspend).ok();
                            } else if !context.covered {
                                wake(
                                    &mut sleep,
                                    view.as_mut(),
                                    platform,
                                    &tx,
                                    &mut rq,
                                    &mut context,
                                );
                            }
                        } else {
                            tx.send(Event::BatteryTick).ok();
                        }
                    }
                    DeviceEvent::RotateScreen(n) => {
                        if context.shared || sleep.stage().is_some() {
                            continue;
                        }

                        if view.is::<RotationValues>() {
                            println!("Gyro rotation: {}", n);
                        }

                        if let Some(rotation_lock) = context.settings.rotation_lock {
                            let orientation = CURRENT_DEVICE.orientation(n);
                            if rotation_lock == RotationLock::Current
                                || (rotation_lock == RotationLock::Portrait
                                    && orientation == Orientation::Landscape)
                                || (rotation_lock == RotationLock::Landscape
                                    && orientation == Orientation::Portrait)
                            {
                                continue;
                            }
                        }

                        // The image viewer turns its image without rotating the display under it,
                        // when the book could follow.
                        if locate_by_id(view.as_ref(), ViewId::ImageViewer).is_some() {
                            if view.might_rotate() {
                                handle_event(
                                    view.as_mut(),
                                    &Event::Device(DeviceEvent::RotateScreen(n)),
                                    &tx,
                                    &mut bus,
                                    &mut rq,
                                    &mut context,
                                );
                            }
                            continue;
                        }

                        tx.send(Event::Select(EntryId::Rotate(n))).ok();
                    }
                    DeviceEvent::UserActivity if context.settings.auto_suspend > 0.0 => {
                        inactive_since = Instant::now();
                    }
                    _ => {
                        handle_event(view.as_mut(), &evt, &tx, &mut bus, &mut rq, &mut context);
                    }
                }
            }
            Event::CheckBattery => {
                schedule_task(
                    TaskId::CheckBattery,
                    Event::CheckBattery,
                    BATTERY_REFRESH_INTERVAL,
                    &tx,
                    &mut tasks,
                );
                if sleep.stage().is_some() {
                    continue;
                }
                if let Ok(v) = context.battery.capacity().map(|v| v[0]) {
                    if v < context.settings.battery.power_off {
                        power_off(view.as_mut(), &mut history, &mut updating, &mut context);
                        exit_status = ExitStatus::PowerOff;
                        break;
                    } else if v < context.settings.battery.warn {
                        context.notices.push("Batterie faible.".to_string());
                    }
                }
            }
            Event::PrepareSuspend => {
                // Sent just before a wake-up: ignored.
                if sleep.stage() != Some(Stage::Preparing) {
                    continue;
                }
                suspend_deferred = false;
                wait_for_all(&mut updating, &mut context);
                if let Some(trial) = &trial {
                    trial.validate();
                }
                let action = sleep.prepare(view.as_mut(), &tx, &mut rq, &mut context);
                apply_wifi(action, "suspend", platform, &tx, &mut context);
            }
            Event::ReaderHub(Notice::SleepDone(seq, status)) => {
                let action =
                    sleep.sync_over(seq, status, view.as_mut(), &tx, &mut rq, &mut context);
                apply_wifi(action, "suspend", platform, &tx, &mut context);
            }
            Event::SleepSyncLimit(seq) => {
                let action = sleep.sync_limit(seq, view.as_mut(), &tx, &mut rq, &mut context);
                apply_wifi(action, "suspend", platform, &tx, &mut context);
            }
            Event::Suspend => {
                if sleep.stage() != Some(Stage::Suspending) {
                    continue;
                }
                // Unreadable means not charging: a guard that can't read the battery must not
                // keep the device awake until it is flat (KOReader #16422).
                let status = context.battery.status();
                let charging = status.as_ref().is_ok_and(|v| v[0].is_wired());
                if !CURRENT_DEVICE.may_suspend(charging) {
                    if !suspend_deferred {
                        println!(
                            "Not suspending while charging (battery: {:?}); retrying every {}s.",
                            status.ok().map(|v| v[0]),
                            sleep_delays.retry.as_secs_f32()
                        );
                        suspend_deferred = true;
                    }
                    sleep.retry_suspend(&tx);
                    continue;
                }
                if suspend_deferred {
                    println!("No longer charging: suspending.");
                    suspend_deferred = false;
                }
                if context.settings.auto_power_off > 0.0 {
                    context.rtc.iter().for_each(|rtc| {
                        rtc.set_alarm(context.settings.auto_power_off)
                            .map_err(|e| eprintln!("Can't set alarm: {:#}.", e))
                            .ok();
                    });
                }
                // The radio switched off at PrepareSuspend must be off before sleeping.
                platform.wait_for_wifi();
                let before = clock::now();
                println!(
                    "{}",
                    before.strftime("Went to sleep on %B %-d, %Y at %H:%M:%S.")
                );
                platform.suspend();
                let after = clock::now();
                println!("{}", after.strftime("Woke up on %B %-d, %Y at %H:%M:%S."));
                platform.resume();
                inactive_since = Instant::now();
                // If the wake is legitimate, the retry will be cancelled by `wake`.
                sleep.retry_suspend(&tx);
                if context.settings.auto_power_off > 0.0 {
                    let dur = SignedDuration::from_secs(
                        (86_400.0 * context.settings.auto_power_off) as i64,
                    );
                    if let Some(fired) = context.rtc.as_ref().and_then(|rtc| {
                        rtc.alarm()
                            .map_err(|e| eprintln!("Can't get alarm: {:#}", e))
                            .map(|rwa| {
                                !rwa.enabled()
                                    || (rwa.year() <= 1970
                                        && (after.timestamp().duration_since(before.timestamp())
                                            - dur)
                                            .as_secs()
                                            .unsigned_abs()
                                            < 3)
                            })
                            .ok()
                    }) {
                        if fired {
                            power_off(view.as_mut(), &mut history, &mut updating, &mut context);
                            exit_status = ExitStatus::PowerOff;
                            break;
                        } else {
                            context.rtc.iter().for_each(|rtc| {
                                rtc.disable_alarm()
                                    .map_err(|e| eprintln!("Can't disable alarm: {:#}.", e))
                                    .ok();
                            });
                        }
                    }
                }
            }
            Event::Select(EntryId::ConnectUsb) | Event::PrepareShare => {
                if context.shared {
                    continue;
                }
                if env::var_os("PLATO_USB_SUPERVISOR").is_none() {
                    tx.send(Event::Notify(
                        "Lecteur USB : mettez à jour le lanceur Plato.".to_string(),
                    ))
                    .ok();
                    continue;
                }

                context.shared = true;
                tasks.clear();
                sleep = Sleep::new(sleep_delays);
                view.handle_event(&Event::Back, &tx, &mut bus, &mut rq, &mut context);
                while let Some(mut item) = history.pop() {
                    item.view
                        .handle_event(&Event::Back, &tx, &mut bus, &mut rq, &mut context);
                    if item.rotation != context.display.rotation {
                        wait_for_all(&mut updating, &mut context);
                        if let Ok(dims) = context.fb.set_rotation(item.rotation) {
                            if let Some(sender) = &raw_sender {
                                sender.send(display_rotate_event(item.rotation)).ok();
                            }
                            context.display.rotation = item.rotation;
                            context.display.dims = dims;
                        }
                    }
                    view = item.view;
                }
                let action = context.wifi.suspend();
                apply_wifi(action, "USB sharing", platform, &tx, &mut context);

                let interm = Intermission::new(context.fb.rect(), IntermKind::Share, &context);
                rq.add(RenderData::new(
                    interm.id(),
                    *interm.rect(),
                    UpdateMode::Full,
                ));
                view.children_mut().push(Box::new(interm) as Box<dyn View>);
                tx.send(Event::Share).ok();
            }
            Event::Share => {
                wait_for_all(&mut updating, &mut context);
                exit_status = ExitStatus::Share;
                break;
            }
            Event::Gesture(ge) => match ge {
                GestureEvent::HoldButtonLong(ButtonCode::Power) => {
                    power_off(view.as_mut(), &mut history, &mut updating, &mut context);
                    exit_status = ExitStatus::PowerOff;
                    break;
                }
                GestureEvent::MultiTap(mut points) => {
                    if points[0].x > points[1].x {
                        points.swap(0, 1);
                    }
                    let rect = context.fb.rect();
                    let r1 = Region::from_point(
                        points[0],
                        rect,
                        context.settings.reader.strip_width,
                        context.settings.reader.corner_width,
                    );
                    let r2 = Region::from_point(
                        points[1],
                        rect,
                        context.settings.reader.strip_width,
                        context.settings.reader.corner_width,
                    );
                    match (r1, r2) {
                        (
                            Region::Corner(DiagDir::NorthWest),
                            Region::Corner(DiagDir::SouthEast),
                        ) => {
                            rq.add(RenderData::new(
                                view.id(),
                                context.fb.rect(),
                                UpdateMode::Full,
                            ));
                        }
                        (
                            Region::Corner(DiagDir::SouthWest),
                            Region::Corner(DiagDir::NorthEast),
                        ) => {
                            tx.send(Event::Select(EntryId::TakeScreenshot)).ok();
                        }
                        _ => (),
                    }
                }
                _ => {
                    handle_event(view.as_mut(), &evt, &tx, &mut bus, &mut rq, &mut context);
                }
            },
            Event::ToggleFrontlight => {
                // Toggling a light that going to sleep turned off would save that as its levels.
                if sleep.light_is_off() {
                    continue;
                }
                context.set_frontlight(!context.settings.frontlight);
                view.handle_event(
                    &Event::ToggleFrontlight,
                    &tx,
                    &mut bus,
                    &mut rq,
                    &mut context,
                );
            }
            Event::Open(_)
            | Event::OpenHtml(..)
            | Event::Select(EntryId::SystemInfo | EntryId::Launch(_))
                if sleep.stage().is_some() =>
            {
                sleep.hold_opening(evt);
            }
            Event::Open(mut info) => {
                // The sync may have applied another position since the tap.
                if reader_hub::is_synced(&context, &info) {
                    if let Some(current) = context.library.book(&info.file.path) {
                        *info = current;
                    }
                }
                let open_toc = info.reading().is_none() && context.settings.open_new_books_at_toc;
                let rotation = context.display.rotation;
                let dithered = context.fb.dithered();
                if let Some(reader_info) = info.reading() {
                    if let Some(n) = reader_info
                        .rotation
                        .map(|n| CURRENT_DEVICE.from_canonical(n))
                    {
                        if CURRENT_DEVICE.orientation(n) != CURRENT_DEVICE.orientation(rotation) {
                            wait_for_all(&mut updating, &mut context);
                            if let Ok(dims) = context.fb.set_rotation(n) {
                                if let Some(sender) = &raw_sender {
                                    sender.send(display_rotate_event(n)).ok();
                                }
                                context.display.rotation = n;
                                context.display.dims = dims;
                            }
                        }
                    }
                    context.fb.set_dithered(reader_info.dithered);
                } else {
                    context.fb.set_dithered(
                        context
                            .settings
                            .reader
                            .dithered_kinds
                            .contains(&info.file.kind),
                    );
                }
                let path = info.file.path.clone();
                let kind = info.file.kind.clone();
                // Before the book is built: a reply arriving meanwhile must leave it alone.
                let open_before = reader_hub::opened(&mut context, &path);
                if let Some(mut r) = Reader::new(context.fb.rect(), *info, &tx, &mut context) {
                    if open_toc {
                        r.open_toc_on_first_open();
                    }
                    context.settings.resume_in_book = true;
                    context.settings.last_book = Some(LastBook {
                        library: context.library.home.clone(),
                        path: path.clone(),
                    });
                    let mut next_view = Box::new(r) as Box<dyn View>;
                    transfer_notifications(
                        view.as_mut(),
                        next_view.as_mut(),
                        &mut rq,
                        &mut context,
                    );
                    history.push(HistoryItem {
                        view,
                        rotation,
                        dithered,
                    });
                    view = next_view;
                } else {
                    reader_hub::not_opened(&mut context, open_before);
                    context
                        .notices
                        .push(if matches!(kind.as_str(), "epub" | "html" | "htm") {
                            "Impossible d'ouvrir ce livre.".to_string()
                        } else {
                            format!("Format non pris en charge : {}.", kind.to_uppercase())
                        });
                    if context.display.rotation != rotation {
                        if let Ok(dims) = context.fb.set_rotation(rotation) {
                            if let Some(sender) = &raw_sender {
                                sender.send(display_rotate_event(rotation)).ok();
                            }
                            context.display.rotation = rotation;
                            context.display.dims = dims;
                        }
                    }
                    context.fb.set_dithered(dithered);
                    rq.add(RenderData::new(view.id(), *view.rect(), UpdateMode::Full));
                    handle_event(
                        view.as_mut(),
                        &Event::Invalid(path),
                        &tx,
                        &mut bus,
                        &mut rq,
                        &mut context,
                    );
                }
            }
            Event::Select(EntryId::About) => {
                let dialog = Dialog::new(
                    ViewId::AboutDialog,
                    None,
                    plato_core::view::common::about_text(),
                    &mut context,
                );
                rq.add(RenderData::new(
                    dialog.id(),
                    *dialog.rect(),
                    UpdateMode::Gui,
                ));
                view.children_mut().push(Box::new(dialog) as Box<dyn View>);
            }
            Event::Select(EntryId::SystemInfo) => {
                view.children_mut().retain(|child| !child.is::<Menu>());
                let html = sys_info_as_html();
                let r = Reader::from_html(context.fb.rect(), &html, None, &tx, &mut context);
                let mut next_view = Box::new(r) as Box<dyn View>;
                transfer_notifications(view.as_mut(), next_view.as_mut(), &mut rq, &mut context);
                history.push(HistoryItem {
                    view,
                    rotation: context.display.rotation,
                    dithered: context.fb.dithered(),
                });
                view = next_view;
            }
            Event::OpenHtml(ref html, ref link_uri) => {
                view.children_mut().retain(|child| !child.is::<Menu>());
                let r = Reader::from_html(
                    context.fb.rect(),
                    html,
                    link_uri.as_deref(),
                    &tx,
                    &mut context,
                );
                let mut next_view = Box::new(r) as Box<dyn View>;
                transfer_notifications(view.as_mut(), next_view.as_mut(), &mut rq, &mut context);
                history.push(HistoryItem {
                    view,
                    rotation: context.display.rotation,
                    dithered: context.fb.dithered(),
                });
                view = next_view;
            }
            Event::Select(EntryId::Launch(app_cmd)) => {
                view.children_mut().retain(|child| !child.is::<Menu>());
                let mut next_view: Box<dyn View> = match app_cmd {
                    AppCmd::Dictionary {
                        ref query,
                        ref language,
                    } => Box::new(DictionaryApp::new(
                        context.fb.rect(),
                        query,
                        language,
                        &tx,
                        &mut rq,
                        &mut context,
                    )),

                    AppCmd::TouchEvents => {
                        Box::new(TouchEvents::new(context.fb.rect(), &mut rq, &mut context))
                    }
                    AppCmd::RotationValues => Box::new(RotationValues::new(
                        context.fb.rect(),
                        &mut rq,
                        &mut context,
                    )),
                };
                transfer_notifications(view.as_mut(), next_view.as_mut(), &mut rq, &mut context);
                history.push(HistoryItem {
                    view,
                    rotation: context.display.rotation,
                    dithered: context.fb.dithered(),
                });
                view = next_view;
            }
            Event::Back => {
                let leaving_book = view
                    .downcast_ref::<Reader>()
                    .is_some_and(|r| !r.is_ephemeral());
                if let Some(item) = history.pop() {
                    view = item.view;
                    if view.is::<Home>() {
                        context.settings.resume_in_book = false;
                    }
                    if item.dithered != context.fb.dithered() {
                        context.fb.set_dithered(item.dithered);
                    }
                    if CURRENT_DEVICE.orientation(item.rotation)
                        != CURRENT_DEVICE.orientation(context.display.rotation)
                    {
                        wait_for_all(&mut updating, &mut context);
                        if let Ok(dims) = context.fb.set_rotation(item.rotation) {
                            if let Some(sender) = &raw_sender {
                                sender.send(display_rotate_event(item.rotation)).ok();
                            }
                            context.display.rotation = item.rotation;
                            context.display.dims = dims;
                        }
                    }
                    view.handle_event(&Event::Reseed, &tx, &mut bus, &mut rq, &mut context);
                    if leaving_book {
                        reader_hub::reader_closed(&mut context);
                    }
                } else if !view.is::<Home>() {
                    break;
                }
            }
            Event::Show(ViewId::Frontlight) => {
                if !context.settings.frontlight {
                    context.set_frontlight(true);
                    view.handle_event(
                        &Event::ToggleFrontlight,
                        &tx,
                        &mut bus,
                        &mut rq,
                        &mut context,
                    );
                }
                let flw = FrontlightWindow::new(&mut context);
                rq.add(RenderData::new(flw.id(), *flw.rect(), UpdateMode::Gui));
                view.children_mut().push(Box::new(flw) as Box<dyn View>);
            }
            Event::ToggleInputHistoryMenu(id, rect) => {
                toggle_input_history_menu(view.as_mut(), id, rect, None, &mut rq, &mut context);
            }
            Event::ToggleNear(ViewId::KeyboardLayoutMenu, rect) => {
                toggle_keyboard_layout_menu(view.as_mut(), rect, None, &mut rq, &mut context);
            }
            Event::Close(ViewId::Frontlight) => {
                if let Some(index) = locate::<FrontlightWindow>(view.as_ref()) {
                    let rect = *view.child(index).rect();
                    view.children_mut().remove(index);
                    rq.add(RenderData::uncover(rect));
                }
            }
            Event::Close(id) => {
                if let Some(index) = locate_by_id(view.as_ref(), id) {
                    // The book takes the orientation the device was turned to while an image
                    // was shown, read only now so that no turn queued before the close is lost;
                    // the rotation redraws the book.
                    let turned = view
                        .child(index)
                        .downcast_ref::<ImageViewer>()
                        .map(ImageViewer::rotation)
                        .filter(|&n| n != context.display.rotation);
                    if turned.is_none() {
                        let rect = overlapping_rectangle(view.child(index));
                        rq.add(RenderData::uncover(rect));
                    }
                    view.children_mut().remove(index);
                    if let Some(n) = turned {
                        tx.send(Event::Select(EntryId::Rotate(n))).ok();
                    }
                }
            }
            Event::Select(EntryId::ToggleInverted) => {
                context.fb.toggle_inverted();
                context.settings.inverted = context.fb.inverted();
                rq.add(RenderData::new(
                    view.id(),
                    context.fb.rect(),
                    UpdateMode::Full,
                ));
            }
            Event::Select(EntryId::ToggleDithered) => {
                context.fb.toggle_dithered();
                rq.add(RenderData::new(
                    view.id(),
                    context.fb.rect(),
                    UpdateMode::Full,
                ));
            }
            Event::Select(EntryId::Rotate(n))
                if n != context.display.rotation && view.might_rotate() =>
            {
                wait_for_all(&mut updating, &mut context);
                if let Ok(dims) = context.fb.set_rotation(n) {
                    if let Some(sender) = &raw_sender {
                        sender.send(display_rotate_event(n)).ok();
                    }
                    context.display.rotation = n;
                    let fb_rect = Rectangle::from(dims);
                    if context.display.dims != dims {
                        context.display.dims = dims;
                        view.resize(fb_rect, &tx, &mut rq, &mut context);
                    } else {
                        rq.add(RenderData::new(
                            view.id(),
                            context.fb.rect(),
                            UpdateMode::Full,
                        ));
                    }
                } else {
                    // A closed image viewer leaves its image on screen for the rotation to redraw.
                    rq.add(RenderData::new(
                        view.id(),
                        context.fb.rect(),
                        UpdateMode::Full,
                    ));
                }
            }
            Event::Select(EntryId::SetRotationLock(rotation_lock)) => {
                context.settings.rotation_lock = rotation_lock;
            }
            Event::Select(EntryId::SetButtonScheme(button_scheme)) => {
                context.settings.button_scheme = button_scheme;

                // Sending a pseudo event into the raw_events channel toggles the inversion in the device_events channel
                match button_scheme {
                    ButtonScheme::Natural => {
                        if let Some(sender) = &raw_sender {
                            sender.send(button_scheme_event(VAL_RELEASE)).ok();
                        }
                    }
                    ButtonScheme::Inverted => {
                        if let Some(sender) = &raw_sender {
                            sender.send(button_scheme_event(VAL_PRESS)).ok();
                        }
                    }
                }
            }
            Event::WifiPoll
            | Event::Select(EntryId::SetWifiMode(..))
            | Event::ReaderHub(Notice::WantWifi { .. }) => {
                let read = || platform.read_radio();
                let (action, reason) = wifi_events::handle(&evt, &mut context, &tx, read);
                apply_wifi(action, reason, platform, &tx, &mut context);
            }
            Event::Select(EntryId::SetSsh(on)) => {
                if let Some(ssh) = &context.ssh {
                    ssh.set(on, &tx);
                }
            }
            Event::Select(EntryId::TakeScreenshot) => {
                let name = clock::now().strftime("screenshot-%Y%m%d_%H%M%S.png");
                let msg = match context.fb.save(&name.to_string()) {
                    Err(e) => format!("{}", e),
                    Ok(_) => format!("Enregistré : {}.", name),
                };
                context.notices.push(msg);
            }
            Event::ReaderHub(..) if !view.is::<Home>() => {
                if let Some(entry) = history.get_mut(0).filter(|entry| entry.view.is::<Home>()) {
                    let (tx, _rx) = mpsc::channel();
                    entry.view.handle_event(
                        &evt,
                        &tx,
                        &mut VecDeque::new(),
                        &mut RenderQueue::new(),
                        &mut context,
                    );
                }
            }
            Event::Notify(msg) => {
                // It would draw over the sleep screen.
                if sleep.stage().is_some() {
                    eprintln!("Not shown over the sleep screen: {msg}");
                    continue;
                }
                context.notices.push(msg);
            }
            Event::Select(EntryId::Restart | EntryId::Reboot | EntryId::Quit) => {
                // Save the current position even if another view covers the reader.
                view.handle_event(
                    &evt,
                    &tx,
                    &mut VecDeque::new(),
                    &mut RenderQueue::new(),
                    &mut context,
                );
                for item in &mut history {
                    item.view.handle_event(
                        &evt,
                        &tx,
                        &mut VecDeque::new(),
                        &mut RenderQueue::new(),
                        &mut context,
                    );
                }
                match evt {
                    Event::Select(EntryId::Restart) => exit_status = ExitStatus::Restart,
                    Event::Select(EntryId::Reboot) => exit_status = ExitStatus::Reboot,
                    _ => {}
                }
                break;
            }
            Event::MightSuspend if context.settings.auto_suspend > 0.0 => {
                if context.shared || sleep.stage().is_some() {
                    inactive_since = Instant::now();
                    continue;
                }
                let seconds = 60.0 * context.settings.auto_suspend;
                if inactive_since.elapsed() > Duration::from_secs_f32(seconds) {
                    sleep.fall_asleep(
                        view.as_mut(),
                        history.iter_mut().map(|item| &mut item.view),
                        &tx,
                        &mut bus,
                        &mut rq,
                        &mut context,
                    );
                }
            }
            _ => {
                handle_event(view.as_mut(), &evt, &tx, &mut bus, &mut rq, &mut context);
            }
        }

        reader_hub::show_question(view.as_mut(), &mut rq, &mut context);
        notification::update(view.as_mut(), &tx, &mut rq, &mut context);
        process_render_queue(view.as_ref(), &mut rq, &mut context, &mut updating);
        if let Some(trial) = trial_timer.take() {
            thread::spawn(move || {
                thread::sleep(UPDATE_TRIAL);
                trial.validate();
            });
        }

        while let Some(ce) = bus.pop_front() {
            tx.send(ce).ok();
        }
    }

    // Every way out of the loop is a voluntary exit.
    if let Some(trial) = &trial {
        trial.validate();
    }

    // USB sharing, restart, power off: the scripts already decided run before Plato exits.
    platform.wait_for_wifi();

    if exit_status == ExitStatus::Restart {
        wait_for_all(&mut updating, &mut context);
    }

    // Off for a sleep, the light keeps the levels saved when going to sleep.
    if !sleep.light_is_off() {
        if context.settings.frontlight {
            context.settings.frontlight_levels = context.frontlight.levels();
        }
    }

    context.library.flush();

    let path = Path::new(SETTINGS_PATH);
    save_toml(&context.settings, path).context("can't save settings")?;

    // Settings already contain the live levels for the next launch.
    if exit_status == ExitStatus::Share && context.settings.frontlight {
        context.frontlight.set_intensity(0.0);
        context.frontlight.set_warmth(0.0);
    }

    Ok(exit_status)
}
