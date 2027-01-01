//! Plays reader-hub's sync cases, shared with the other clients; their format is described in its
//! `dev/sync-cases/README.md`.

use super::adopt::adopt;
use super::fixtures::{doc, manifest, pos, server_state};
use super::queue::{mark_sent, record_local};
use super::types::{ClientState, Kind, LocalDoc, LocalStatus, Update};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::{env, fs};

const DOC: &str = "d";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    steps: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Sync(Sync),
    Lost(Lost),
    Read(Read),
    Mark(Mark),
    Expect(Expectation),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sync {
    sync: Server,
    #[serde(default)]
    tokens: BTreeMap<String, i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    cycle: i64,
    status: String,
    fraction: f64,
    rev: i64,
    write: String,
    #[serde(default = "first_file")]
    file: String,
}

fn first_file() -> String {
    "v1".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lost {
    lost: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    read: f64,
    #[serde(rename = "as")]
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mark {
    mark: Marked,
    #[serde(rename = "as")]
    name: String,
    token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Marked {
    Read,
    Unread,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expectation {
    expect: Expected,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expected {
    queue: Vec<Map<String, Value>>,
    position: Option<f64>,
    status: Option<String>,
}

#[derive(Default)]
struct Client {
    state: ClientState,
    /// The case's names of updates and cycle tokens, by real ID.
    names: BTreeMap<String, String>,
}

impl Client {
    fn play(&mut self, step: Step) -> Result<(), String> {
        match step {
            Step::Sync(s) => self.sync(s),
            Step::Lost(l) => {
                if !l.lost {
                    return Err("\"lost\" is not true".into());
                }
                mark_sent(&mut self.state);
            }
            Step::Read(r) => {
                let status = match self.state.docs.get(DOC).map(|d| d.local.status) {
                    Some(LocalStatus::Finished) => LocalStatus::Finished,
                    _ => LocalStatus::Reading,
                };
                let u = self.record(status, Some(r.read))?;
                self.names.insert(u.id, r.name);
            }
            Step::Mark(Mark { mark, name, token }) => match (mark, token) {
                (Marked::Read, None) => {
                    // Plato always reports a page for a finished book: the first if none is known.
                    let known = self
                        .state
                        .docs
                        .get(DOC)
                        .and_then(|d| d.local.position.as_ref());
                    let fraction = known.map_or(0.0, |p| p.fraction);
                    let u = self.record(LocalStatus::Finished, Some(fraction))?;
                    self.names.insert(u.id, name);
                }
                (Marked::Unread, Some(token)) => {
                    let u = self.record(LocalStatus::New, None)?;
                    let real = u.new_cycle_token.ok_or("no cycle token was generated")?;
                    self.names.insert(u.id, name);
                    self.names.insert(real, token);
                }
                _ => return Err("\"token\" goes with \"unread\" only".into()),
            },
            Step::Expect(e) => self.check(e.expect)?,
        }
        Ok(())
    }

    /// Records what Plato reports, which must queue an update: the one returned.
    fn record(&mut self, status: LocalStatus, fraction: Option<f64>) -> Result<Update, String> {
        let before = self.state.queue.last().map(|u| u.id.clone());
        self.record_local(status, fraction);
        let last = self.state.queue.last();
        last.filter(|u| Some(&u.id) != before.as_ref())
            .cloned()
            .ok_or_else(|| "nothing was queued".into())
    }

    fn record_local(&mut self, status: LocalStatus, fraction: Option<f64>) {
        let file = self
            .state
            .manifest
            .as_ref()
            .and_then(|m| m.documents.first())
            .map_or_else(first_file, |d| d.file.clone());
        let mut position = fraction.map(pos);
        if let Some(p) = &mut position {
            p.file = file;
        }
        let local = LocalDoc {
            id: DOC.into(),
            status,
            position,
        };
        record_local(&mut self.state, &[local]);
    }

    /// The whole queue answered with `s`, then the library Plato then holds, recorded.
    fn sync(&mut self, s: Sync) {
        mark_sent(&mut self.state);
        let sent: Vec<String> = self.state.queue.iter().map(|u| u.id.clone()).collect();
        let write = self.real(&s.sync.write);
        let mut server = server_state(
            s.sync.cycle,
            &s.sync.status,
            s.sync.fraction,
            s.sync.rev,
            &write,
        );
        server.position.file = s.sync.file.clone();
        let mut document = doc(DOC, server);
        document.file = s.sync.file.clone();
        let mut reply = manifest(vec![document]);
        reply.tokens = s
            .tokens
            .iter()
            .map(|(name, &n)| (self.real(name), n))
            .collect();
        let held = BTreeMap::from([(DOC.to_string(), s.sync.file)]);
        adopt(&mut self.state, &sent, reply, &held, &[]);
        if let Some(d) = self.state.docs.get(DOC) {
            let (status, fraction) = (d.local.status, d.local.position.as_ref());
            self.record_local(status, fraction.map(|p| p.fraction));
        }
    }

    /// The real ID of `name`, or `name` itself: another writer's.
    fn real(&self, name: &str) -> String {
        let found = self.names.iter().find(|(_, n)| *n == name);
        found.map_or(name, |(id, _)| id).to_string()
    }

    fn name(&self, id: &str) -> String {
        self.names.get(id).map_or(id, String::as_str).to_string()
    }

    fn check(&self, expected: Expected) -> Result<(), String> {
        let queue: Vec<Value> = self.state.queue.iter().map(|u| self.describe(u)).collect();
        let mut matches = queue.len() == expected.queue.len();
        for (want, got) in expected.queue.iter().zip(&queue) {
            for (field, value) in want {
                let got = got
                    .get(field)
                    .ok_or_else(|| format!("unknown queue field {field:?}"))?;
                matches &= match value.as_f64() {
                    Some(n) => got.as_f64() == Some(n),
                    None => got == value,
                };
            }
        }
        if !matches {
            return Err(format!(
                "queue: expected {}, got {}",
                json!(expected.queue),
                json!(queue)
            ));
        }
        let d = self.state.docs.get(DOC).ok_or("the document is unknown")?;
        let position = d.local.position.as_ref().map_or(0.0, |p| p.fraction);
        if expected.position.is_some_and(|p| p != position) {
            return Err(format!(
                "position: expected {:?}, got {position}",
                expected.position
            ));
        }
        let status = match d.local.status {
            LocalStatus::New => "unread",
            LocalStatus::Reading => "reading",
            LocalStatus::Finished => "read",
        };
        if expected.status.as_ref().is_some_and(|s| s != status) {
            return Err(format!(
                "status: expected {:?}, got {status:?}",
                expected.status
            ));
        }
        Ok(())
    }

    /// `u` with the fields and names of the cases.
    fn describe(&self, u: &Update) -> Value {
        json!({
            "kind": match u.kind {
                Kind::SetPosition => "set_position",
                Kind::MarkRead => "mark_read",
                Kind::MarkUnread => "mark_unread",
            },
            "fraction": u.position.as_ref().map(|p| p.fraction),
            "file": u.position.as_ref().map(|p| &p.file),
            "cycle": u.cycle,
            "cycle_token": u.cycle_token.as_ref().map(|t| self.name(t)),
            "new_cycle_token": u.new_cycle_token.as_ref().map(|t| self.name(t)),
            "base_rev": u.base_rev,
            "prev_write": self.name(&u.prev_write_id),
            "as": self.name(&u.id),
        })
    }
}

fn play(case: Case) -> Result<(), String> {
    let mut client = Client::default();
    for (i, step) in case.steps.into_iter().enumerate() {
        Step::deserialize(&step)
            .map_err(|_| format!("unknown step {step}"))
            .and_then(|s| client.play(s))
            .map_err(|e| format!("{:?}, step {}: {e}", case.name, i + 1))?;
    }
    Ok(())
}

#[test]
fn a_mark_read_step_queues_the_read() {
    let case = json!({"name": "read", "steps": [
        {"sync": {"cycle": 1, "status": "reading", "fraction": 0.5, "rev": 1, "write": "w"}},
        {"mark": "read", "as": "r"},
        {"expect": {
            "queue": [{"kind": "mark_read", "as": "r", "cycle": 1}],
            "position": 0.5,
            "status": "read",
        }},
        {"sync": {"cycle": 1, "status": "read", "fraction": 0.5, "rev": 1, "write": "w"}},
        {"expect": {"queue": [], "status": "read"}},
    ]});
    play(serde_json::from_value(case).unwrap()).unwrap();
}

#[test]
fn a_book_marked_read_unopened_is_reported_at_its_first_page() {
    let mut client = Client::default();
    for step in [
        json!({"sync": {"cycle": 1, "status": "reading", "fraction": 0.5, "rev": 1, "write": "w"}}),
        json!({"mark": "unread", "as": "u", "token": "t"}),
        json!({"mark": "read", "as": "r"}),
    ] {
        client.play(Step::deserialize(&step).unwrap()).unwrap();
    }
    assert_eq!(client.state.docs[DOC].local.position, Some(pos(0.0)));
}

#[test]
#[ignore = "needs reader-hub's cases: READER_HUB_DIR"]
fn shared_sync_cases() {
    let dir = PathBuf::from(env::var_os("READER_HUB_DIR").expect("READER_HUB_DIR is not set"));
    let path = dir.join("dev/sync-cases/cases.json");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let cases: Vec<Case> = serde_json::from_str(&text).expect("cases.json");
    assert!(!cases.is_empty(), "no case in {}", path.display());
    let total = cases.len();
    let failed: Vec<String> = cases.into_iter().filter_map(|c| play(c).err()).collect();
    assert!(
        failed.is_empty(),
        "{} of {total} cases fail:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
