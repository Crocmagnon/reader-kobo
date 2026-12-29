use std::env;
use std::thread;
use std::process::{Command, Stdio};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicUsize, Ordering};
use plato_core::wifi::{self, Action, Radio};
use plato_core::sleep::Stage;
use plato_core::ssh::{self, Ssh};
use plato_core::anyhow::{Error, Context as ResultExt};
use plato_core::chrono::Local;
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::framebuffer::{Framebuffer, KoboFramebuffer1, KoboFramebuffer2};
use plato_core::view::{View, Event};
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::input::{InputEvent, usb_events, raw_events, device_events};
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::gesture::gesture_events;
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::frontlight::{Frontlight, LightLevels, StandardFrontlight, NaturalFrontlight, PremixedFrontlight};
use plato_core::lightsensor::{LightSensor, KoboLightSensor};
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::battery::{Battery, KoboBattery};
use plato_core::device::CURRENT_DEVICE;
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
use plato_core::device::FrontlightKind;
use plato_core::rtc::Rtc;
use plato_core::context::Context;
use plato_app::platform::Platform;

#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
const FB_DEVICE: &str = "/dev/fb0";
const RTC_DEVICE: &str = "/dev/rtc0";
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
const TOUCH_INPUTS: [&str; 5] = ["/dev/input/by-path/platform-2-0010-event",
                                 "/dev/input/by-path/platform-1-0038-event",
                                 "/dev/input/by-path/platform-1-0010-event",
                                 "/dev/input/by-path/platform-0-0010-event",
                                 "/dev/input/event1"];
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
const BUTTON_INPUTS: [&str; 4] = ["/dev/input/by-path/platform-gpio-keys-event",
                                  "/dev/input/by-path/platform-ntx_event0-event",
                                  "/dev/input/by-path/platform-mxckpd-event",
                                  "/dev/input/event0"];
#[cfg(not(all(target_arch = "arm", target_env = "musl")))]
const POWER_INPUTS: [&str; 3] = ["/dev/input/by-path/platform-bd71828-pwrkey.6.auto-event",
                                 "/dev/input/by-path/platform-bd71828-pwrkey.4.auto-event",
                                 "/dev/input/by-path/platform-bd71828-pwrkey-event"];

type Job = Box<dyn FnOnce() + Send>;

/// Runs the Kobo's Wi-Fi scripts one after the other, off the UI thread: switching the radio on
/// takes seconds.
static WIFI_SCRIPTS: LazyLock<Sender<Job>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<Job>();
    thread::spawn(move || rx.into_iter().for_each(|job| job()));
    tx
});
/// Scripts sent and not finished yet: meanwhile the interface's state is in flux.
static WIFI_SCRIPTS_PENDING: AtomicUsize = AtomicUsize::new(0);

/// Waits until the Wi-Fi scripts sent so far have run.
fn wait_for_wifi_scripts() {
    let (done, finished) = mpsc::channel();
    WIFI_SCRIPTS.send(Box::new(move || { done.send(()).ok(); })).ok();
    finished.recv().ok();
}

fn run_wifi_script(action: Action) {
    match action {
        Action::SwitchOn => {
            Command::new("scripts/wifi-enable.sh").status().ok();
        },
        Action::SwitchOff => {
            Command::new("scripts/wifi-disable.sh").status().ok();
        },
        Action::Scan => {
            // Fails quietly if the interface is still coming up.
            let interface = env::var("INTERFACE").unwrap_or_default();
            for command in ["scan", "reassociate"] {
                Command::new("wpa_cli").args(["-i", &interface, command])
                       .stdout(Stdio::null()).stderr(Stdio::null())
                       .status().ok();
            }
        },
    }
}

/// The Kobo's radio: on when its interface is up, connected when it has a default route.
fn read_radio() -> Radio {
    let Ok(interface) = env::var("INTERFACE") else { return Radio::Off };
    let up = std::fs::read_to_string(format!("/sys/class/net/{interface}/flags")).ok()
                .and_then(|f| i64::from_str_radix(f.trim().trim_start_matches("0x"), 16).ok())
                .is_some_and(|flags| flags & 1 != 0);
    if !up {
        return Radio::Off;
    }
    let routed = std::fs::read_to_string("/proc/net/route")
                     .is_ok_and(|r| wifi::has_default_route(&r, &interface));
    if routed {
        let level = std::fs::read_to_string("/proc/net/wireless").ok()
                        .and_then(|w| wifi::signal_level(&w, &interface));
        Radio::Connected(level)
    } else {
        Radio::On
    }
}

/// Logs what the driver reports about the signal, once per connection: the signal level shown
/// comes from `/proc/net/wireless`, whose scale differs between Wi-Fi drivers.
fn log_signal() {
    thread::spawn(|| {
        let interface = env::var("INTERFACE").unwrap_or_default();
        let wireless = std::fs::read_to_string("/proc/net/wireless").unwrap_or_default();
        let line = wireless.lines().find(|l| l.trim_start().starts_with(&format!("{interface}:")))
                           .unwrap_or("none").trim().to_string();
        let poll = Command::new("wpa_cli").args(["-i", &interface, "signal_poll"]).output()
                          .map(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" "))
                          .unwrap_or_default();
        eprintln!("wifi: {} signal: /proc/net/wireless: {line}; signal_poll: {poll}",
                  Local::now().format("%Y-%m-%d %H:%M:%S"));
    });
}

/// One change at a time: two scripts would rewrite the same configuration.
static SSH_SCRIPT: Mutex<()> = Mutex::new(());

struct KoboSsh;

/// Whether an `sshd` process runs, the server or an open session.
fn sshd_runs() -> bool {
    std::fs::read_dir("/proc").is_ok_and(|entries| {
        entries.flatten().any(|e| std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == "sshd"))
    })
}

/// The keys in root's `authorized_keys`, those the server accepts.
fn accepted_keys() -> usize {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let home = passwd.lines().find_map(|l| l.strip_prefix("root:")?.split(':').nth(4));
    home.and_then(|home| std::fs::read_to_string(Path::new(home).join(".ssh/authorized_keys")).ok())
        .map_or(0, |keys| count_keys(&keys))
}

fn count_keys(authorized_keys: &str) -> usize {
    authorized_keys.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).count()
}

/// The message to show; `None` if the script had nothing to say.
fn run_ssh_script(action: &str) -> Option<String> {
    let _guard = SSH_SCRIPT.lock();
    let mut command = Command::new("/bin/sh");
    command.args(["scripts/ssh.sh", action]).stdin(Stdio::null());
    let (success, output) = match ssh::close_files_on_exec(&mut command).output() {
        Ok(o) => (o.status.success(),
                  format!("{}{}", String::from_utf8_lossy(&o.stderr), String::from_utf8_lossy(&o.stdout))),
        Err(e) => (false, e.to_string()),
    };
    if success && output.trim().is_empty() {
        return None;
    }
    eprintln!("ssh {action}: {}\n{}", if success { "done" } else { "failed" }, output.trim_end());
    // The script's last line is its outcome.
    Some(output.lines().rev().find(|l| !l.trim().is_empty())
               .map_or_else(|| "SSH : échec, voir info.log".to_string(), str::to_string))
}

/// Runs the script beside the main loop, and shows its message.
fn spawn_ssh_script(action: &'static str, hub: &Sender<Event>) {
    let hub = hub.clone();
    thread::spawn(move || {
        if let Some(message) = run_ssh_script(action) {
            hub.send(Event::Notify(message)).ok();
        }
    });
}

impl Ssh for KoboSsh {
    fn status(&self) -> ssh::Status {
        let address = Command::new("scripts/ip.sh").output().ok()
                              .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                              .filter(|a| !a.is_empty());
        ssh::Status { running: sshd_runs(),
                      enabled: Path::new("/mnt/onboard/.kobo/ssh-enabled").exists(),
                      address,
                      keys: accepted_keys() }
    }

    fn set(&self, on: bool, hub: &Sender<Event>) {
        spawn_ssh_script(if on { "on" } else { "off" }, hub);
    }

    fn repair(&self, hub: &Sender<Event>) {
        spawn_ssh_script("repair", hub);
    }
}

pub struct Kobo;

impl Platform for Kobo {
    #[cfg(not(all(target_arch = "arm", target_env = "musl")))]
    fn framebuffer(&mut self) -> Result<Box<dyn Framebuffer>, Error> {
        let fb: Box<dyn Framebuffer> = if CURRENT_DEVICE.mark() != 8 {
            Box::new(KoboFramebuffer1::new(FB_DEVICE).context("can't create framebuffer")?)
        } else {
            Box::new(KoboFramebuffer2::new(FB_DEVICE).context("can't create framebuffer")?)
        };
        Ok(fb)
    }

    #[cfg(not(all(target_arch = "arm", target_env = "musl")))]
    fn battery(&mut self) -> Result<Box<dyn Battery>, Error> {
        Ok(Box::new(KoboBattery::new().context("can't create battery")?) as Box<dyn Battery>)
    }

    #[cfg(not(all(target_arch = "arm", target_env = "musl")))]
    fn frontlight(&mut self, levels: LightLevels) -> Result<Box<dyn Frontlight>, Error> {
        let frontlight = match CURRENT_DEVICE.frontlight_kind() {
            FrontlightKind::Standard => Box::new(StandardFrontlight::new(levels.intensity)
                                            .context("can't create standard frontlight")?) as Box<dyn Frontlight>,
            FrontlightKind::Natural => Box::new(NaturalFrontlight::new(levels.intensity, levels.warmth)
                                            .context("can't create natural frontlight")?) as Box<dyn Frontlight>,
            FrontlightKind::Premixed => Box::new(PremixedFrontlight::new(levels.intensity, levels.warmth)
                                            .context("can't create premixed frontlight")?) as Box<dyn Frontlight>,
        };
        Ok(frontlight)
    }

    #[cfg(not(all(target_arch = "arm", target_env = "musl")))]
    fn start_inputs(&mut self, context: &Context, hub: &Sender<Event>) -> Option<Sender<InputEvent>> {
        let (raw_sender, touch_screen) = {
            let mut paths = Vec::new();
            for ti in &TOUCH_INPUTS {
                if Path::new(ti).exists() {
                    paths.push(ti.to_string());
                    break;
                }
            }
            for bi in &BUTTON_INPUTS {
                if Path::new(bi).exists() {
                    paths.push(bi.to_string());
                    break;
                }
            }
            for pi in &POWER_INPUTS {
                if Path::new(pi).exists() {
                    paths.push(pi.to_string());
                    break;
                }
            }

            let (sender, raw_receiver) = raw_events(paths);
            (Some(sender), gesture_events(device_events(raw_receiver, context.display, context.settings.button_scheme)))

        };

        let tx2 = hub.clone();

        thread::spawn(move || {
            while let Ok(evt) = touch_screen.recv() {
                tx2.send(evt).ok();
            }
        });

        let usb_port = usb_events();
        let tx3 = hub.clone();
        thread::spawn(move || {
            while let Ok(evt) = usb_port.recv() {
                tx3.send(Event::Device(evt)).ok();
            }
        });

        raw_sender
    }

    fn ssh(&mut self) -> Option<Box<dyn Ssh>> {
        // Never on the Voyage, whatever a jailbreak put there.
        (!cfg!(all(target_arch = "arm", target_env = "musl")) && Path::new("/usr/sbin/sshd").exists())
            .then(|| Box::new(KoboSsh) as Box<dyn Ssh>)
    }

    fn rtc(&mut self) -> Option<Rtc> {
        Rtc::new(RTC_DEVICE)
            .map_err(|e| eprintln!("Can't open RTC device: {:#}.", e))
            .ok()
    }

    fn light_sensor(&mut self) -> Result<Box<dyn LightSensor>, Error> {
        let lightsensor = if CURRENT_DEVICE.has_lightsensor() {
            Box::new(KoboLightSensor::new().context("can't create light sensor")?) as Box<dyn LightSensor>
        } else {
            Box::new(0u16) as Box<dyn LightSensor>
        };
        Ok(lightsensor)
    }

    fn next_event(&mut self, events: &Receiver<Event>, _view: &dyn View, _stage: Option<Stage>,
                  _context: &mut Context) -> Option<Event> {
        events.recv().ok()
    }

    fn apply_wifi(&mut self, action: Action, _hub: &Sender<Event>) {
        WIFI_SCRIPTS_PENDING.fetch_add(1, Ordering::SeqCst);
        WIFI_SCRIPTS.send(Box::new(move || {
            run_wifi_script(action);
            WIFI_SCRIPTS_PENDING.fetch_sub(1, Ordering::SeqCst);
        })).ok();
    }

    fn wait_for_wifi(&mut self) {
        wait_for_wifi_scripts();
    }

    fn read_radio(&self) -> Option<Radio> {
        // While a script runs, the interface may not show its result yet.
        (WIFI_SCRIPTS_PENDING.load(Ordering::SeqCst) == 0).then(read_radio)
    }

    fn log_signal(&self) {
        log_signal();
    }

    fn essid(&self) -> String {
        Command::new("scripts/essid.sh").output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim_end().to_string())
                .unwrap_or_default()
    }

    fn suspend(&mut self) {
        Command::new("scripts/suspend.sh")
                .status()
                .ok();
    }

    fn resume(&mut self) {
        Command::new("scripts/resume.sh")
                .status()
                .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_lines_and_comments_are_not_keys() {
        assert_eq!(count_keys("ssh-ed25519 AAAA fixe\n\n# portable\nssh-ed25519 BBBB portable\n"), 2);
        assert_eq!(count_keys(""), 0);
    }
}
