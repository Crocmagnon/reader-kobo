//! Remote control for the emulator, so that a script (or an agent) can drive it headless.
//!
//! Enabled when `PLATO_CONTROL_SOCKET` names a Unix socket path. One command per connection
//! line, one reply line (`ok`, `ok <detail>` or `err <message>`):
//!
//! - `tap X Y`
//! - `hold X Y [MS]` (long press, default 1500 ms)
//! - `swipe X1 Y1 X2 Y2 [MS]` (default 300 ms)
//! - `button forward|backward|power|light|home [MS]` (press then release; a long press on `power`
//!   quits the emulator, as it powers the e-reader off)
//! - `shot PATH` (saves the framebuffer as PNG)
//! - `netup hold|release` (`hold` retains the simulated connection; `release` reports it if the
//!   radio is on)
//! - `state` (one JSON line, read-only: `view` is `home`, `reader` or `other`; `status` is the
//!   reader-hub status line or null; home adds `titles` (current directory) and `dirs` (the
//!   library's top directories); reader adds `path`, `page`, `pages`, `sync_line` (the text of
//!   the bars' sync line, or null), `layout` (the settings common to every book: `font_size`,
//!   `line_height`, `margin_width`, `ignore_document_css`), `panel` (the layout panel is open), `search`
//!   (the number of hits of the current search, or null), `results` (their list is open), `note` (a
//!   footnote window is open) and `question`: null, or the reader-hub position question, its `lines` and
//!   the centres of its `stay` and `go` buttons). Every view has `notification` and `level` (the text of the bottom and top banners in
//!   sight, or null), `sleep` (null, `preparing`, `syncing`, `suspending` or `asleep`),
//!   `sleep_screen` (shown over the view), `sleep_status` (the text of its banner, or null),
//!   `light` (current intensity) and `radio` (`off`, `on` or `connected`)
//!
//! Coordinates are framebuffer pixels.

use plato_core::context::Context;
use plato_core::geom::{Point, Rectangle};
use plato_core::input::{ButtonCode, ButtonStatus, DeviceEvent, FingerStatus};
use plato_core::pt;
use plato_core::view::common::{locate, locate_by_id};
use plato_core::view::dialog::Dialog;
use plato_core::view::home::Home;
use plato_core::view::intermission::Intermission;
use plato_core::view::notification::{Band, Notification};
use plato_core::view::reader::search_results::SearchResults;
use plato_core::view::reader::Reader;
use plato_core::view::{View, ViewId};
use plato_core::wifi::Radio;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// What only the main loop can answer.
pub enum Query {
    Shot(String),
    State,
    NetUp { hold: bool },
}

/// A query and where to send its reply detail.
pub type Request = (Query, Sender<Result<String, String>>);

/// Answers a query about the screen on the main loop; `sleep` as in `state`.
pub fn answer(
    query: Query,
    view: &dyn View,
    sleep: Option<&str>,
    context: &mut Context,
) -> Result<String, String> {
    match query {
        Query::Shot(path) => context
            .fb
            .save(&path)
            .map(|_| path)
            .map_err(|e| e.to_string()),
        Query::State => {
            let mut state = state(view, context);
            let banner = |edge| {
                let (index, banner) =
                    view.children().iter().enumerate().find_map(|(i, child)| {
                        child
                            .downcast_ref::<Notification>()
                            .filter(|n| n.edge() == edge)
                            .map(|n| (i, n))
                    })?;
                let hidden = view.children()[index + 1..]
                    .iter()
                    .any(|child| child.rect().contains(banner.rect()));
                (!hidden).then(|| banner.text())
            };
            state["notification"] = json!(banner(Band::Bottom));
            state["level"] = json!(banner(Band::Top));
            state["sleep"] = json!(sleep);
            let sleep_screen = locate::<Intermission>(view)
                .and_then(|index| view.child(index).downcast_ref::<Intermission>());
            state["sleep_screen"] = json!(sleep_screen.is_some());
            state["sleep_status"] = json!(sleep_screen.and_then(Intermission::status));
            state["light"] = json!(context.frontlight.levels().intensity);
            state["radio"] = json!(match context.wifi.radio() {
                Radio::Off => "off",
                Radio::On => "on",
                Radio::Connected(_) => "connected",
            });
            Ok(state.to_string())
        }
        Query::NetUp { .. } => Err("netup is handled by the platform".to_string()),
    }
}

fn state(view: &dyn View, context: &Context) -> serde_json::Value {
    let status = plato_core::reader_hub::ui::status_text(context);
    if let Some(home) = view.downcast_ref::<Home>() {
        let titles: Vec<_> = home.visible_books().iter().map(|i| &i.title).collect();
        let (_, dirs) = context.library.list(&context.library.home, None, true);
        let dirs: Vec<_> = dirs
            .iter()
            .filter_map(|d| d.file_name())
            .map(|d| d.to_string_lossy())
            .collect();
        json!({"view": "home", "status": status, "titles": titles, "dirs": dirs})
    } else if let Some(reader) = view.downcast_ref::<Reader>() {
        let (path, page, pages) = reader.location();
        let question = locate_by_id(reader, ViewId::PositionDialog)
            .and_then(|index| reader.child(index).downcast_ref::<Dialog>())
            .map(|dialog| {
                let centre = |rect: &Rectangle| [(rect.min.x + rect.max.x) / 2, (rect.min.y + rect.max.y) / 2];
                let buttons = dialog.button_rects();
                json!({"lines": dialog.lines(), "stay": centre(&buttons[0]), "go": centre(&buttons[1])})
            });
        json!({"view": "reader", "status": status, "sync_line": reader.sync_line(), "path": path, "page": page, "pages": pages,
               "question": question, "layout": layout(context),
               "panel": locate_by_id(reader, ViewId::LayoutPanel).is_some(),
               "search": reader.search_hits(), "results": locate::<SearchResults>(reader).is_some(),
               "note": locate_by_id(reader, ViewId::FootnotePopup).is_some()})
    } else {
        json!({"view": "other", "status": status})
    }
}

fn layout(context: &Context) -> serde_json::Value {
    let reader = &context.settings.reader;
    json!({"font_size": reader.font_size, "line_height": reader.line_height, "margin_width": reader.margin_width, "ignore_document_css": reader.ignore_document_css})
}

pub fn start(path: &str, ty: Sender<DeviceEvent>) -> Receiver<Request> {
    let (queries, shot_rx) = mpsc::channel();
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).expect("can't bind the control socket");
    println!("Control socket listening on {}.", path);
    let start = Instant::now();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let ty = ty.clone();
            let queries = queries.clone();
            thread::spawn(move || serve(stream, ty, queries, start));
        }
    });
    shot_rx
}

fn serve(stream: UnixStream, ty: Sender<DeviceEvent>, queries: Sender<Request>, start: Instant) {
    let mut out = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        let reply = match run(&line, &ty, &queries, start) {
            Ok(detail) if detail.is_empty() => "ok".to_string(),
            Ok(detail) => format!("ok {}", detail),
            Err(e) => format!("err {}", e),
        };
        if writeln!(out, "{}", reply).is_err() {
            return;
        }
    }
}

fn run(
    line: &str,
    ty: &Sender<DeviceEvent>,
    queries: &Sender<Request>,
    start: Instant,
) -> Result<String, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let num = |i: usize| -> Result<i32, String> {
        words
            .get(i)
            .ok_or(format!("missing argument {}", i))?
            .parse::<i32>()
            .map_err(|e| e.to_string())
    };
    let opt_ms = |i: usize, default: u64| -> Result<u64, String> {
        words
            .get(i)
            .map_or(Ok(default), |w| w.parse::<u64>().map_err(|e| e.to_string()))
    };
    let now = || start.elapsed().as_secs_f64();
    let finger = |status, position: Point| {
        ty.send(DeviceEvent::Finger {
            id: 0,
            status,
            position,
            time: now(),
        })
        .ok();
    };
    match words.first().copied() {
        Some("tap") => {
            let p = pt!(num(1)?, num(2)?);
            finger(FingerStatus::Down, p);
            thread::sleep(Duration::from_millis(60));
            finger(FingerStatus::Up, p);
            Ok(String::new())
        }
        Some("hold") => {
            let p = pt!(num(1)?, num(2)?);
            finger(FingerStatus::Down, p);
            thread::sleep(Duration::from_millis(opt_ms(3, 1500)?));
            finger(FingerStatus::Up, p);
            Ok(String::new())
        }
        Some("swipe") => {
            let (a, b) = (pt!(num(1)?, num(2)?), pt!(num(3)?, num(4)?));
            let steps = 10;
            let pause = Duration::from_millis(opt_ms(5, 300)? / steps as u64);
            finger(FingerStatus::Down, a);
            for i in 1..=steps {
                thread::sleep(pause);
                let p = pt!(a.x + (b.x - a.x) * i / steps, a.y + (b.y - a.y) * i / steps);
                finger(
                    if i == steps {
                        FingerStatus::Up
                    } else {
                        FingerStatus::Motion
                    },
                    p,
                );
            }
            Ok(String::new())
        }
        Some("button") => {
            let code = match words.get(1).copied() {
                Some("forward") => ButtonCode::Forward,
                Some("backward") => ButtonCode::Backward,
                Some("power") => ButtonCode::Power,
                Some("light") => ButtonCode::Light,
                Some("home") => ButtonCode::Home,
                other => return Err(format!("unknown button {:?}", other)),
            };
            ty.send(DeviceEvent::Button {
                time: now(),
                code,
                status: ButtonStatus::Pressed,
            })
            .ok();
            thread::sleep(Duration::from_millis(opt_ms(2, 80)?));
            ty.send(DeviceEvent::Button {
                time: now(),
                code,
                status: ButtonStatus::Released,
            })
            .ok();
            Ok(String::new())
        }
        Some("rotate") => {
            let n = num(1)?;
            if !(0..4).contains(&n) {
                return Err(format!("rotation {} not in 0..4", n));
            }
            ty.send(DeviceEvent::RotateScreen(n as i8)).ok();
            Ok(String::new())
        }
        Some("shot") => {
            let path = words.get(1).ok_or("missing path")?.to_string();
            ask(queries, Query::Shot(path))
        }
        Some("state") => ask(queries, Query::State),
        Some("netup") => {
            let hold = match words.get(1).copied() {
                Some("hold") => true,
                Some("release") => false,
                other => return Err(format!("netup takes hold or release, not {:?}", other)),
            };
            ask(queries, Query::NetUp { hold })
        }
        other => Err(format!("unknown command {:?}", other)),
    }
}

fn ask(queries: &Sender<Request>, query: Query) -> Result<String, String> {
    let (tx, rx) = mpsc::channel();
    queries.send((query, tx)).map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(25))
        .map_err(|e| e.to_string())?
}
