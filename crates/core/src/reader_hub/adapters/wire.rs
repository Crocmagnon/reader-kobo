//! JSON exchanged with reader-hub; field names match the server's `wire.go`.

use super::Response;
use crate::reader_hub::domain::ports::{Hub, HubError};
use crate::reader_hub::domain::types::{self as domain, Batch, Reply};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;
use ureq::http::header::{AUTHORIZATION, CONTENT_TYPE};
use ureq::Agent;

/// Bounds each step of a request, and the sync's reply as a whole.
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncRequest {
    pub updates: Vec<Update>,
    pub held: BTreeMap<String, String>,
    /// Left out when empty: the request stays as an older server knows it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saves: Vec<Save>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Save {
    pub id: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveResult {
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    SetPosition,
    MarkRead,
    MarkUnread,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Update {
    pub id: String,
    pub document_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle_token: Option<String>,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_cycle_token: Option<String>,
    pub base_rev: i64,
    pub prev_write_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub format: u32,
    pub file: String,
    pub spine: usize,
    pub fraction: f64,
    pub approximate: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub libraries: Vec<LibraryDef>,
    #[serde(default)]
    pub groups: Vec<GroupDef>,
    pub documents: Vec<Document>,
    pub tokens: BTreeMap<String, i64>,
    /// Absent from an older server's reply.
    #[serde(default)]
    pub saves: Vec<SaveResult>,
    pub count: usize,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SortKey {
    pub field: String,
    pub desc: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryDef {
    pub id: String,
    pub name: String,
    pub sources: Vec<String>,
    pub labels: Vec<String>,
    pub status: String,
    pub sort: Vec<SortKey>,
    /// The ID of its group in `groups`, or empty.
    #[serde(default)]
    pub group: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupDef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub id: String,
    pub source: String,
    pub title: String,
    pub site: String,
    pub lang: String,
    pub description: String,
    pub authors: Vec<String>,
    pub labels: Vec<String>,
    /// RFC 3339, kept as the server sent it.
    pub added_at: String,
    pub file: String,
    pub file_size: u64,
    #[serde(default)]
    pub series: String,
    /// 0: none.
    #[serde(default)]
    pub series_index: f64,
    pub state: State,
    pub ranks: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub cycle: i64,
    /// unread | reading | read
    pub status: String,
    pub position: Position,
    pub position_rev: i64,
    pub position_write_id: String,
}

/// Parses a sync reply, refusing truncated, partial or malformed manifests.
pub fn parse_reply(body: &[u8]) -> Result<Reply, HubError> {
    let m: Manifest = serde_json::from_slice(body).map_err(|_| HubError::Incomplete)?;
    if !m.complete || m.documents.len() != m.count {
        return Err(HubError::Incomplete);
    }
    Ok(m.into())
}

/// The reader-hub server over HTTP.
pub struct HttpHub {
    client: Agent,
    /// Bounds the whole body of the sync's reply.
    timeout: Duration,
    url: String,
    token: String,
}

impl HttpHub {
    pub fn new(url: &str, token: &str) -> Self {
        // ponytail: one 30 s timeout covers downloads too; split it if big files time out.
        HttpHub {
            client: super::http_client(TIMEOUT),
            timeout: TIMEOUT,
            url: super::base_url(url),
            token: token.to_string(),
        }
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token)
    }
}

/// For the log, which never holds the server's address: some of ureq's errors quote it, a
/// certificate made for another name does too.
fn describe(e: ureq::Error) -> String {
    let e = format!("{e:?}");
    let quotes_address = [
        "BadUri",
        "BadLocationHeader",
        "NotValidForName",
        "RequireHttpsOnly",
        "ConnectProxyFailed",
    ];
    match quotes_address.iter().find(|q| e.contains(*q)) {
        Some(q) => format!("{q} (address withheld)"),
        None => e,
    }
}

/// 401/403 → Unauthorized; connection failures → NoNetwork; timeouts and other non-2xx →
/// Unreachable.
fn checked(r: Result<Response, ureq::Error>) -> Result<Response, HubError> {
    let r = r.map_err(|e| match e {
        e if super::is_connect(&e) => HubError::NoNetwork,
        // A POST answered 307 or 308, as a front end does for an `http://` address: ureq
        // doesn't send the body again, and the token would not follow to https anyway.
        ureq::Error::RedirectFailed => HubError::Unauthorized,
        _ => HubError::Unreachable,
    })?;
    match r.status().as_u16() {
        401 | 403 => Err(HubError::Unauthorized),
        _ if !r.status().is_success() => Err(HubError::Unreachable),
        _ => Ok(r),
    }
}

impl Hub for HttpHub {
    fn sync(&self, batch: &Batch) -> Result<Reply, HubError> {
        let request =
            serde_json::to_vec(&SyncRequest::from(batch)).map_err(|_| HubError::Unreachable)?;
        let r = self
            .client
            .post(format!("{}/api/v1/sync", self.url))
            .header(AUTHORIZATION, self.bearer())
            .header(CONTENT_TYPE, "application/json")
            .config()
            .timeout_recv_body(Some(self.timeout))
            .build()
            .send(&request[..]);
        // ureq stops at 10 MB unless told otherwise; a large library's manifest may exceed it.
        let body = checked(r)?
            .body_mut()
            .with_config()
            .limit(u64::MAX)
            .read_to_vec()
            .map_err(|_| HubError::Unreachable)?;
        parse_reply(&body)
    }

    fn fetch(&self, version: &str, size: u64, dest: &Path) -> Result<(), String> {
        let mut r = self
            .client
            .get(format!("{}/api/v1/files/{}", self.url, version))
            .header(AUTHORIZATION, self.bearer())
            .call()
            .map_err(describe)?;
        if !r.status().is_success() {
            return Err(format!("HTTP {}", r.status()));
        }
        let mut f = Hashed {
            file: File::create(dest).map_err(|e| format!("{}: {e}", dest.display()))?,
            hasher: Sha256::new(),
            size: 0,
        };
        // Its errors are the network's as well as the disk's, a full one for instance.
        io::copy(&mut r.body_mut().as_reader(), &mut f)
            .map_err(|e| format!("cut after {} bytes: {e:?}", f.size))?;
        f.file.sync_all().map_err(|e| format!("sync: {e}"))?;
        if f.size != size {
            return Err(format!("{} bytes instead of {size}", f.size));
        }
        let sha256: String = f
            .hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if sha256 != version {
            return Err(format!("SHA-256 {sha256} instead of {version}"));
        }
        Ok(())
    }
}

/// A file, and the hash and size of what was written to it.
struct Hashed {
    file: File,
    hasher: Sha256,
    size: u64,
}

impl Write for Hashed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.file.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.size += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl From<&Batch> for SyncRequest {
    fn from(b: &Batch) -> Self {
        SyncRequest {
            updates: b.updates.iter().map(Update::from).collect(),
            held: b.held.clone(),
            saves: b
                .saves
                .iter()
                .map(|s| Save {
                    id: s.id.clone(),
                    url: s.url.clone(),
                })
                .collect(),
        }
    }
}

impl From<&domain::Update> for Update {
    fn from(u: &domain::Update) -> Self {
        Update {
            id: u.id.clone(),
            document_id: u.document_id.clone(),
            cycle: u.cycle,
            cycle_token: u.cycle_token.clone(),
            kind: match u.kind {
                domain::Kind::SetPosition => Kind::SetPosition,
                domain::Kind::MarkRead => Kind::MarkRead,
                domain::Kind::MarkUnread => Kind::MarkUnread,
            },
            position: u.position.clone().map(Position::from),
            new_cycle_token: u.new_cycle_token.clone(),
            base_rev: u.base_rev,
            prev_write_id: u.prev_write_id.clone(),
        }
    }
}

impl From<domain::Position> for Position {
    fn from(p: domain::Position) -> Self {
        let domain::Position {
            format,
            file,
            spine,
            fraction,
            approximate,
        } = p;
        Position {
            format,
            file,
            spine,
            fraction,
            approximate,
        }
    }
}

impl From<Position> for domain::Position {
    fn from(p: Position) -> Self {
        let Position {
            format,
            file,
            spine,
            fraction,
            approximate,
        } = p;
        domain::Position {
            format,
            file,
            spine,
            fraction,
            approximate,
        }
    }
}

impl From<Manifest> for Reply {
    fn from(m: Manifest) -> Self {
        Reply {
            libraries: m.libraries.into_iter().map(Into::into).collect(),
            groups: m.groups.into_iter().map(Into::into).collect(),
            documents: m.documents.into_iter().map(Into::into).collect(),
            tokens: m.tokens,
            saves: m
                .saves
                .into_iter()
                .map(|s| domain::SaveResult {
                    id: s.id,
                    error: (!s.ok).then(|| {
                        s.error
                            .filter(|e| !e.is_empty())
                            .unwrap_or_else(|| "erreur inconnue".into())
                    }),
                })
                .collect(),
        }
    }
}

impl From<GroupDef> for domain::GroupDef {
    fn from(g: GroupDef) -> Self {
        domain::GroupDef {
            id: g.id,
            name: g.name,
        }
    }
}

impl From<LibraryDef> for domain::LibraryDef {
    fn from(l: LibraryDef) -> Self {
        domain::LibraryDef {
            id: l.id,
            name: l.name,
            sources: l.sources,
            labels: l.labels,
            status: l.status,
            sort: l
                .sort
                .into_iter()
                .map(|k| domain::SortKey {
                    field: k.field,
                    desc: k.desc,
                })
                .collect(),
            group: l.group,
        }
    }
}

impl From<Document> for domain::ServerDoc {
    fn from(d: Document) -> Self {
        domain::ServerDoc {
            id: d.id,
            source: d.source,
            title: d.title,
            site: d.site,
            lang: d.lang,
            description: d.description,
            authors: d.authors,
            labels: d.labels,
            added_at: d.added_at,
            file: d.file,
            file_size: d.file_size,
            series: d.series,
            series_index: d.series_index,
            state: domain::ServerState {
                cycle: d.state.cycle,
                status: d.state.status,
                position: d.state.position.into(),
                position_rev: d.state.position_rev,
                position_write_id: d.state.position_write_id,
            },
            ranks: d.ranks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_hub::domain::fixtures::*;
    use crate::reader_hub::test_support::{
        http, manifest, read_request, serve, serve_each, without_group_keys, TempDir,
        MANIFEST as FIXTURE,
    };

    #[test]
    fn manifest_fixture_round_trips() {
        let r = parse_reply(FIXTURE.as_bytes()).unwrap();
        assert_eq!(r.documents.len(), 2);
        assert_eq!(r.tokens["tok-1"], 3);
        assert_eq!(r.documents[0].ranks["readeck-unread"], 0);
        let m: Manifest = serde_json::from_str(FIXTURE).unwrap();
        let again: Manifest = serde_json::from_slice(&serde_json::to_vec(&m).unwrap()).unwrap();
        assert_eq!(again, m);
    }

    #[test]
    fn old_manifest_without_new_fields_parses() {
        let mut v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        without_group_keys(&mut v);
        let r = parse_reply(&serde_json::to_vec(&v).unwrap()).unwrap();
        assert!(r.groups.is_empty());
        assert!(r.libraries.iter().all(|l| l.group.is_empty()));
        assert!(r
            .documents
            .iter()
            .all(|d| d.series.is_empty() && d.series_index == 0.0));
    }

    #[test]
    fn save_results_parse() {
        // Absent (an older server): nothing handled.
        assert!(parse_reply(FIXTURE.as_bytes()).unwrap().saves.is_empty());
        let mut v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        v["saves"] = serde_json::json!([
            {"id": "a", "ok": true},
            {"id": "b", "ok": false, "error": "Readeck n'est pas configuré"},
            {"id": "c", "ok": false},
        ]);
        let r = parse_reply(&serde_json::to_vec(&v).unwrap()).unwrap();
        let result = |id: &str, error: Option<&str>| domain::SaveResult {
            id: id.into(),
            error: error.map(Into::into),
        };
        assert_eq!(
            r.saves,
            [
                result("a", None),
                result("b", Some("Readeck n'est pas configuré")),
                result("c", Some("erreur inconnue")),
            ]
        );
    }

    #[test]
    fn saves_are_sent_only_when_queued() {
        let mut b = batch();
        assert!(!serde_json::to_value(SyncRequest::from(&b))
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("saves"));
        b.saves = vec![domain::SaveRequest {
            id: "s".into(),
            url: "https://a.example/".into(),
        }];
        let v = serde_json::to_value(SyncRequest::from(&b)).unwrap();
        assert_eq!(
            v["saves"],
            serde_json::json!([{"id": "s", "url": "https://a.example/"}])
        );
    }

    #[test]
    fn incomplete_reply_is_rejected() {
        let not_complete = FIXTURE.replace("\"complete\":true", "\"complete\":false");
        assert_eq!(
            parse_reply(not_complete.as_bytes()),
            Err(HubError::Incomplete)
        );
        let bad_count = FIXTURE.replace("\"count\":2", "\"count\":3");
        assert_eq!(parse_reply(bad_count.as_bytes()), Err(HubError::Incomplete));
        let half = &FIXTURE.as_bytes()[..FIXTURE.len() / 2];
        assert_eq!(parse_reply(half), Err(HubError::Incomplete));
    }

    #[test]
    fn update_serializes_like_wire_go() {
        let u = Update {
            id: "u".into(),
            document_id: "d".into(),
            cycle: None,
            cycle_token: Some("t".into()),
            kind: Kind::MarkUnread,
            position: None,
            new_cycle_token: Some("n".into()),
            base_rev: 1,
            prev_write_id: "".into(),
        };
        let v: serde_json::Value = serde_json::to_value(&u).unwrap();
        let o = v.as_object().unwrap();
        assert!(!o.contains_key("cycle") && !o.contains_key("position"));
        assert_eq!(o["kind"], "mark_unread");
        assert_eq!(o["cycle_token"], "t");
        assert_eq!(o["new_cycle_token"], "n");
    }

    #[test]
    fn wire_round_trips_through_domain() {
        let m: Manifest = serde_json::from_str(FIXTURE).unwrap();
        let r = parse_reply(FIXTURE.as_bytes()).unwrap();
        assert_eq!(r.tokens, m.tokens);
        assert_eq!(r.libraries.len(), 2);
        assert_eq!(r.libraries[0].sort[0].field, "added_at");
        assert_eq!(
            r.groups,
            [domain::GroupDef {
                id: "g".into(),
                name: "Auteurs".into()
            }]
        );
        assert_eq!((&*r.libraries[0].group, &*r.libraries[1].group), ("", "g"));
        assert_eq!(
            (&*r.documents[0].series, r.documents[0].series_index),
            ("Arsène Lupin", 2.5)
        );
        assert_eq!(r.documents.len(), m.documents.len());
        for (d, w) in r.documents.iter().zip(&m.documents) {
            assert_eq!((&d.id, &d.file, &d.ranks), (&w.id, &w.file, &w.ranks));
            let (s, ws) = (&d.state, &w.state);
            assert_eq!(
                (s.cycle, &s.status, s.position_rev, &s.position_write_id),
                (ws.cycle, &ws.status, ws.position_rev, &ws.position_write_id)
            );
            assert_eq!(Position::from(s.position.clone()), ws.position);
        }

        let update = |id: &str,
                      kind,
                      position,
                      cycle,
                      cycle_token: Option<&str>,
                      new_token: Option<&str>| {
            domain::Update {
                id: id.into(),
                document_id: "d".into(),
                cycle,
                cycle_token: cycle_token.map(Into::into),
                kind,
                position,
                new_cycle_token: new_token.map(Into::into),
                base_rev: 1,
                prev_write_id: "".into(),
                sent: false,
            }
        };
        let batch = Batch {
            updates: vec![
                update(
                    "s",
                    domain::Kind::SetPosition,
                    Some(pos(0.5)),
                    Some(2),
                    None,
                    None,
                ),
                update("r", domain::Kind::MarkRead, None, Some(2), None, None),
                update(
                    "u",
                    domain::Kind::MarkUnread,
                    None,
                    None,
                    Some("t"),
                    Some("n"),
                ),
            ],
            held: held(),
            saves: vec![],
        };
        let v = serde_json::to_value(SyncRequest::from(&batch)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "updates": [
                    {"id": "s", "document_id": "d", "cycle": 2, "kind": "set_position",
                     "position": {"format": 1, "file": "v1", "spine": 0, "fraction": 0.5, "approximate": true},
                     "base_rev": 1, "prev_write_id": ""},
                    {"id": "r", "document_id": "d", "cycle": 2, "kind": "mark_read",
                     "base_rev": 1, "prev_write_id": ""},
                    // As update_serializes_like_wire_go asserts: no cycle, no position.
                    {"id": "u", "document_id": "d", "cycle_token": "t", "kind": "mark_unread",
                     "new_cycle_token": "n", "base_rev": 1, "prev_write_id": ""},
                ],
                "held": {"d": "v1"},
            })
        );
    }

    #[test]
    fn each_sync_opens_a_new_connection() {
        use std::io::{BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (accepted, connections) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                accepted.send(()).unwrap();
                // Keep-alive: answers every request the connection carries.
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.unwrap());
                    while read_request(&mut reader).is_some() {
                        let ok = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{FIXTURE}",
                            FIXTURE.len()
                        );
                        reader.get_mut().write_all(ok.as_bytes()).unwrap();
                    }
                });
            }
        });
        let hub = HttpHub::new(&url, "t");
        hub.sync(&batch()).unwrap();
        hub.sync(&batch()).unwrap();
        assert_eq!(connections.try_iter().count(), 2);
    }

    fn batch() -> Batch {
        Batch {
            updates: vec![],
            held: held(),
            saves: vec![],
        }
    }

    #[test]
    fn http_sync_posts_batch_with_bearer() {
        let (url, req) = serve(http("200 OK", FIXTURE));
        let reply = HttpHub::new(&url, "tok").sync(&batch()).unwrap();
        assert_eq!(reply, manifest());
        let req = req.recv().unwrap();
        assert!(req.starts_with("POST /api/v1/sync HTTP/1.1\r\n"), "{req}");
        assert!(req
            .to_ascii_lowercase()
            .contains("authorization: bearer tok\r\n"));
        assert!(
            req.to_ascii_lowercase().contains(&format!(
                "user-agent: reader-kobo/{} (kobo ",
                crate::reader_hub::VERSION
            )),
            "{req}"
        );
        assert!(req
            .to_ascii_lowercase()
            .contains("content-type: application/json\r\n"));
        // Nothing here decompresses a reply.
        assert!(
            !req.to_ascii_lowercase().contains("accept-encoding"),
            "{req}"
        );
        assert!(
            req.ends_with(r#"{"updates":[],"held":{"d":"v1"}}"#),
            "{req}"
        );
    }

    #[test]
    fn http_statuses_map_to_hub_errors() {
        for (status, err) in [
            ("401 Unauthorized", HubError::Unauthorized),
            ("403 Forbidden", HubError::Unauthorized),
            ("500 Internal Server Error", HubError::Unreachable),
        ] {
            let (url, _req) = serve(http(status, ""));
            assert_eq!(HttpHub::new(&url, "t").sync(&batch()), Err(err), "{status}");
        }
        let (url, _req) = serve(http("200 OK", &FIXTURE[..FIXTURE.len() / 2]));
        assert_eq!(
            HttpHub::new(&url, "t").sync(&batch()),
            Err(HubError::Incomplete)
        );
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        assert_eq!(
            HttpHub::new(&url, "t").sync(&batch()),
            Err(HubError::NoNetwork)
        );
    }

    /// SHA-256 of "epub bytes".
    const EPUB_SHA: &str = "227dae38658f29c3a8494e65302e70b406162c2f581845339dfa19cbfad839d4";

    #[test]
    fn http_fetch_downloads_or_fails_on_cut_body() {
        let dir = TempDir::new("fetch");
        let dest = dir.join("f.part");

        let (url, req) = serve(http("200 OK", "epub bytes"));
        HttpHub::new(&url, "tok")
            .fetch(EPUB_SHA, 10, &dest)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "epub bytes");
        let req = req.recv().unwrap();
        assert!(
            req.starts_with(&format!("GET /api/v1/files/{EPUB_SHA} HTTP/1.1\r\n")),
            "{req}"
        );
        assert!(req
            .to_ascii_lowercase()
            .contains("authorization: bearer tok\r\n"));
    }

    #[test]
    fn a_fetch_refuses_what_is_not_the_file() {
        let dir = TempDir::new("wire-refused");
        let dest = dir.join("f");
        let cut =
            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nhalf".to_vec();
        for (response, why) in [
            (cut, "cut after"),
            (http("404 Not Found", ""), "HTTP 404"),
            (http("200 OK", "epub"), "4 bytes instead of 10"),
            (http("200 OK", "epub BYTES"), "SHA-256"),
        ] {
            let (url, _req) = serve(response);
            let err = HttpHub::new(&url, "t")
                .fetch(EPUB_SHA, 10, &dest)
                .unwrap_err();
            assert!(err.contains(why), "{why}: {err}");
        }
    }

    #[test]
    fn an_unknown_host_is_no_network() {
        // RFC 2606: .invalid never resolves.
        let hub = HttpHub::new("http://no-such-host.invalid", "t");
        assert_eq!(hub.sync(&batch()), Err(HubError::NoNetwork));
    }

    /// Reads one request, writes `answer`, then keeps the connection open for `hold`.
    fn answer_once(scheme: &str, answer: &'static [u8], hold: Duration) -> String {
        use std::io::{BufReader, Read};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("{scheme}://{}", listener.local_addr().unwrap());
        let tls = scheme == "https";
        std::thread::spawn(move || {
            let mut reader = BufReader::new(listener.accept().unwrap().0);
            if tls {
                // A TLS hello is no line of text.
                reader.read_exact(&mut [0; 5]).unwrap();
            } else {
                read_request(&mut reader);
            }
            let _ = reader.get_mut().write_all(answer);
            std::thread::sleep(hold);
        });
        url
    }

    #[test]
    fn a_failed_tls_handshake_is_no_network() {
        let plain = b"HTTP/1.1 400 Bad Request\r\n\r\n";
        for answer in [&plain[..], &[]] {
            let url = answer_once("https", answer, Duration::ZERO);
            assert_eq!(
                HttpHub::new(&url, "t").sync(&batch()),
                Err(HubError::NoNetwork)
            );
        }
    }

    #[test]
    fn a_connection_closed_without_a_reply_is_unreachable() {
        let url = answer_once("http", b"", Duration::ZERO);
        assert_eq!(
            HttpHub::new(&url, "t").sync(&batch()),
            Err(HubError::Unreachable)
        );
    }

    #[test]
    fn a_stalled_reply_to_a_sync_times_out() {
        let half = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf";
        let url = answer_once("http", half, Duration::from_secs(10));
        let mut hub = HttpHub::new(&url, "t");
        // Only this bound is shortened: the client's own, per read, stays at 30 s.
        hub.timeout = Duration::from_millis(200);
        let start = std::time::Instant::now();
        assert_eq!(hub.sync(&batch()), Err(HubError::Unreachable));
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn a_reply_over_10_mb_is_read_whole() {
        let padded = format!("{FIXTURE}{}", " ".repeat(11 * 1024 * 1024));
        let (url, _req) = serve(http("200 OK", &padded));
        assert_eq!(HttpHub::new(&url, "t").sync(&batch()), Ok(manifest()));
    }

    fn redirect(status: &str, location: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\n\
             Connection: close\r\n\r\n"
        )
        .into_bytes()
    }

    #[test]
    fn a_redirect_to_another_host_does_not_get_the_token() {
        let dir = TempDir::new("redirect-host");
        let (there, second) = serve(http("200 OK", "epub bytes"));
        let there = there.replace("127.0.0.1", "localhost");
        let (url, first) = serve(redirect("302 Found", &format!("{there}/x")));
        HttpHub::new(&url, "tok")
            .fetch(EPUB_SHA, 10, &dir.join("f"))
            .unwrap();
        let first = first.recv().unwrap().to_ascii_lowercase();
        assert!(first.contains("authorization: bearer tok\r\n"), "{first}");
        let second = second.recv().unwrap().to_ascii_lowercase();
        assert!(!second.contains("authorization"), "{second}");
    }

    #[test]
    fn a_redirect_on_the_same_host_keeps_the_token() {
        let dir = TempDir::new("redirect-same");
        let (url, req) = serve_each(vec![
            redirect("307 Temporary Redirect", "/x"),
            http("200 OK", "epub bytes"),
        ]);
        HttpHub::new(&url, "tok")
            .fetch(EPUB_SHA, 10, &dir.join("f"))
            .unwrap();
        req.recv().unwrap();
        let second = req.recv().unwrap().to_ascii_lowercase();
        assert!(second.starts_with("get /x http/1.1\r\n"), "{second}");
        assert!(second.contains("authorization: bearer tok\r\n"), "{second}");
    }

    #[test]
    fn a_sync_redirected_to_https_says_the_token_is_refused() {
        let (url, req) = serve(redirect("308 Permanent Redirect", "https://localhost:1/"));
        assert_eq!(
            HttpHub::new(&url, "t").sync(&batch()),
            Err(HubError::Unauthorized)
        );
        req.recv().unwrap();
    }

    #[test]
    fn logged_errors_never_quote_the_address() {
        let dir = TempDir::new("wire-address");
        let err = HttpHub::new("private.example", "secret")
            .fetch(EPUB_SHA, 10, &dir.join("f"))
            .unwrap_err();
        assert!(!err.contains("private") && !err.contains("secret"), "{err}");
        let (url, _req) = serve(redirect("302 Found", "https://private example/x"));
        let err = HttpHub::new(&url, "t")
            .fetch(EPUB_SHA, 10, &dir.join("f"))
            .unwrap_err();
        assert!(!err.contains("private"), "{err}");
        let wrong_name =
            rustls::Error::InvalidCertificate(rustls::CertificateError::NotValidForNameContext {
                expected: rustls::pki_types::ServerName::try_from("private.example").unwrap(),
                presented: vec!["other.example".into()],
            });
        let err = describe(ureq::Error::Rustls(wrong_name));
        assert!(
            err.contains("NotValidForName") && !err.contains("example"),
            "{err}"
        );
    }
}
