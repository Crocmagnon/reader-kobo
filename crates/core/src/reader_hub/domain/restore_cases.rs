//! Read and unread marks against a server restored from a backup, following the rules of
//! reader-hub's `reconcile.go`.

use super::adopt::{adopt, adopt_applying, confirm, hold};
use super::fixtures::*;
use super::queue::{mark_sent, record_local};
use super::types::{ClientState, Kind, LocalStatus, Plan, Reply, ServerState, Update};
use std::collections::{BTreeMap, BTreeSet};

struct Server {
    state: ServerState,
    tokens: BTreeMap<String, i64>,
    seen: BTreeSet<String>,
}

impl Server {
    fn at(cycle: i64, status: &str, fraction: f64, rev: i64, write: &str) -> Server {
        Server {
            state: server_state(cycle, status, fraction, rev, write),
            tokens: BTreeMap::new(),
            seen: BTreeSet::new(),
        }
    }

    fn apply(&mut self, u: &Update) {
        if !self.seen.insert(u.id.clone()) {
            return;
        }
        // Invalid: neither a cycle nor a token, as before anything was adopted.
        if u.cycle_token.is_none() && u.cycle.unwrap_or(0) == 0 {
            return;
        }
        let s = &mut self.state;
        let cycle = match &u.cycle_token {
            Some(t) => self.tokens.get(t).copied().unwrap_or(0),
            None => u.cycle.unwrap_or(0),
        };
        if cycle > s.cycle {
            return;
        }
        if cycle < s.cycle {
            if let Some(t) = &u.new_cycle_token {
                self.tokens.entry(t.clone()).or_insert(s.cycle);
            }
            return;
        }
        match u.kind {
            Kind::MarkRead => s.status = "read".into(),
            Kind::MarkUnread => {
                s.cycle += 1;
                s.status = "unread".into();
                s.position = pos(0.0);
                s.position_rev += 1;
                s.position_write_id = u.id.clone();
                if let Some(t) = &u.new_cycle_token {
                    self.tokens.insert(t.clone(), s.cycle);
                }
            }
            Kind::SetPosition => {
                let Some(p) = u.position.clone() else {
                    return;
                };
                let current = u.base_rev == s.position_rev
                    || (!u.prev_write_id.is_empty() && u.prev_write_id == s.position_write_id);
                if !current && p.fraction <= s.position.fraction {
                    return;
                }
                if s.status == "unread" && p.fraction > 0.0 {
                    s.status = "reading".into();
                }
                s.position = p;
                s.position_rev += 1;
                s.position_write_id = u.id.clone();
            }
        }
    }

    fn sync(&mut self, batch: &[Update]) -> Reply {
        batch.iter().for_each(|u| self.apply(u));
        let mut reply = manifest(vec![doc("d", self.state.clone())]);
        for u in batch {
            for t in [&u.cycle_token, &u.new_cycle_token].into_iter().flatten() {
                if let Some(&n) = self.tokens.get(t) {
                    reply.tokens.insert(t.clone(), n);
                }
            }
        }
        reply
    }
}

fn send(s: &mut ClientState) -> Vec<Update> {
    mark_sent(s);
    s.queue.clone()
}

fn sent_ids(batch: &[Update]) -> Vec<String> {
    batch.iter().map(|u| u.id.clone()).collect()
}

fn receive(s: &mut ClientState, server: &mut Server, batch: &[Update], open: &[&str]) -> Plan {
    let reply = server.sync(batch);
    adopt(s, &sent_ids(batch), reply, &held(), open)
}

fn exchange(s: &mut ClientState, server: &mut Server) -> Plan {
    let batch = send(s);
    receive(s, server, &batch, &[])
}

/// Exchanges until nothing is left to send.
fn settle(s: &mut ClientState, server: &mut Server) {
    for _ in 0..4 {
        exchange(s, server);
    }
    assert!(s.queue.is_empty(), "{:?}", s.queue);
}

fn read_to(s: &mut ClientState, status: LocalStatus, fraction: f64) {
    record_local(s, &local(status, Some(fraction)));
}

fn mark_unread(s: &mut ClientState) {
    record_local(s, &local(LocalStatus::New, None));
}

fn queued(s: &ClientState) -> Vec<(Kind, Option<i64>)> {
    s.queue.iter().map(|u| (u.kind.clone(), u.cycle)).collect()
}

fn reads(s: &ClientState) -> Vec<Option<i64>> {
    let marks = s.queue.iter().filter(|u| u.kind == Kind::MarkRead);
    marks.map(|u| u.cycle).collect()
}

fn cycle(s: &ClientState) -> Option<i64> {
    s.docs["d"].adopted.as_ref().map(|a| a.cycle)
}

/// A book read to its end, the server having acknowledged it.
fn finished(server_cycle: i64) -> (ClientState, Server) {
    let mut s = client(server_state(server_cycle, "reading", 0.1, 3, "w0"));
    let mut server = Server::at(server_cycle, "reading", 0.1, 3, "w0");
    read_to(&mut s, LocalStatus::Finished, 0.1);
    settle(&mut s, &mut server);
    assert_eq!(server.state.status, "read");
    (s, server)
}

/// Restored to a backup taken between the last position and the "read" (no revision moved), or
/// to one of an earlier cycle.
#[test]
fn a_read_the_restored_server_lost_is_sent_again_once() {
    for (ours, theirs, open) in [(1, 1, false), (1, 1, true), (2, 1, false), (2, 1, true)] {
        let case = format!("cycle {ours} restored to {theirs}, open {open}");
        let open: &[&str] = if open { &["d"] } else { &[] };
        let (mut s, _) = finished(ours);
        let mut server = Server::at(theirs, "reading", 0.1, 3, "w0");

        let batch = send(&mut s);
        let plan = receive(&mut s, &mut server, &batch, open);
        assert!(plan.apply_status.is_empty(), "{case}: {plan:?}");
        assert_eq!(s.docs["d"].local.status, LocalStatus::Finished, "{case}");
        assert_eq!(reads(&s), [Some(theirs)], "{case}");

        let batch = send(&mut s);
        receive(&mut s, &mut server, &batch, open);
        assert_eq!(server.state.status, "read", "{case}");
        assert!(s.queue.is_empty(), "{case}: {:?}", s.queue);
        let batch = send(&mut s);
        receive(&mut s, &mut server, &batch, open);
        assert!(s.queue.is_empty(), "{case}: {:?}", s.queue);
        assert_eq!(cycle(&s), Some(theirs), "{case}");
    }
}

/// Plato reports the first page of a book marked read without being opened.
#[test]
fn a_book_marked_read_unopened_takes_the_restored_position() {
    for (ours, theirs, rev) in [(2, 1, 3), (2, 1, 4), (2, 1, 5), (1, 1, 3)] {
        for open in [false, true] {
            let case = format!("cycle {ours} restored to {theirs}, revision {rev}, open {open}");
            let mut s = client(server_state(ours, "unread", 0.0, 4, "other"));
            let mut server = Server::at(ours, "unread", 0.0, 4, "other");
            read_to(&mut s, LocalStatus::Finished, 0.0);
            settle(&mut s, &mut server);
            assert_eq!(server.state.status, "read", "{case}");

            let mut server = Server::at(theirs, "reading", 0.5, rev, "elsewhere");
            let batch = send(&mut s);
            let open: &[&str] = if open { &["d"] } else { &[] };
            let mut plan = receive(&mut s, &mut server, &batch, open);
            assert_eq!(queued(&s), [(Kind::MarkRead, Some(theirs))], "{case}");
            if !open.is_empty() {
                assert!(plan.apply_position.is_empty(), "{case}: {plan:?}");
                read_to(&mut s, LocalStatus::Finished, 0.0);
                plan = exchange(&mut s, &mut server);
            }
            assert_eq!(plan.apply_position, [("d".into(), pos(0.5))], "{case}");

            read_to(&mut s, LocalStatus::Finished, 0.5);
            settle(&mut s, &mut server);
            assert_eq!(server.state.status, "read", "{case}");
            assert_eq!(server.state.position, pos(0.5), "{case}");
        }
    }
}

/// The restored server takes our unread: its start is no position to go back to.
#[test]
fn a_page_read_in_a_book_marked_read_survives_our_unread_restored() {
    let mut s = client(server_state(1, "reading", 0.3, 5, "other"));
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Finished, 0.0);

    let mut server = Server::at(1, "reading", 0.2, 3, "older");
    let batch = send(&mut s);
    receive(&mut s, &mut server, &batch, &["d"]);
    read_to(&mut s, LocalStatus::Finished, 0.75);
    let plan = exchange(&mut s, &mut server);
    assert!(plan.apply_position.is_empty(), "{plan:?}");
}

/// The restored position may be our own write of an earlier cycle, and the page Plato reports for
/// the book may be unknown.
#[test]
fn a_position_of_ours_restored_is_applied_to_a_book_marked_read_unopened() {
    for page in [Some(0.0), None] {
        for open in [false, true] {
            let case = format!("page {page:?}, open {open}");
            let mut s = client(server_state(1, "unread", 0.0, 2, "other"));
            let mut server = Server::at(1, "unread", 0.0, 2, "other");
            read_to(&mut s, LocalStatus::Reading, 0.5);
            settle(&mut s, &mut server);
            let backup = server.state.clone();
            assert_eq!(
                backup.position_write_id, s.docs["d"].last_write_id,
                "{case}"
            );

            let mut server = Server::at(2, "unread", 0.0, 4, "other");
            exchange(&mut s, &mut server);
            s.docs.get_mut("d").unwrap().local.position = None;
            record_local(&mut s, &local(LocalStatus::Finished, page));
            settle(&mut s, &mut server);

            server.state = backup;
            let batch = send(&mut s);
            let open: &[&str] = if open { &["d"] } else { &[] };
            let mut plan = receive(&mut s, &mut server, &batch, open);
            if !open.is_empty() {
                plan = exchange(&mut s, &mut server);
            }
            assert_eq!(plan.apply_position, [("d".into(), pos(0.5))], "{case}");
            settle(&mut s, &mut server);
            assert_eq!(server.state.status, "read", "{case}");
            assert_eq!(server.state.position.fraction, 0.5, "{case}");
        }
    }
}

#[test]
fn a_read_lost_is_sent_again_while_the_file_is_missing() {
    let (mut s, _) = finished(2);
    let mut server = Server::at(1, "reading", 0.1, 3, "w0");
    let reply = server.sync(&[]);
    adopt(&mut s, &[], reply, &BTreeMap::new(), &[]);
    assert_eq!(reads(&s), [Some(1)], "{:?}", s.queue);
    settle(&mut s, &mut server);
    assert_eq!(server.state.status, "read");
}

/// Another device went further on the restored server: the plan that brings its page is not
/// applied, and planned again.
#[test]
fn a_read_is_sent_again_once_when_plato_skips_the_plan() {
    let (mut s, _) = finished(2);
    let mut server = Server::at(1, "reading", 0.8, 9, "other");
    for number in 1..=2 {
        let before = s.docs.clone();
        let batch = send(&mut s);
        let reply = server.sync(&batch);
        let plan = adopt_applying(&mut s, &sent_ids(&batch), reply, &held(), &[], |_, _| true);
        let moved: Vec<String> = plan.apply_position.into_iter().map(|(id, _)| id).collect();
        hold(&mut s, number, &before, &moved);
        confirm(&mut s, number, &moved.iter().cloned().collect());
        assert!(reads(&s).len() <= 1, "{:?}", s.queue);
    }
    settle(&mut s, &mut server);
    assert_eq!(server.state.status, "read");
}

#[test]
fn a_newer_cycle_takes_no_read_back() {
    let (mut s, mut server) = finished(1);
    server.state = server_state(2, "unread", 0.0, 9, "other");
    for open in [&["d"][..], &["d"], &[]] {
        let batch = send(&mut s);
        receive(&mut s, &mut server, &batch, open);
        assert!(s.queue.is_empty(), "{:?}", s.queue);
    }
    assert_eq!(s.docs["d"].local.status, LocalStatus::New);
}

/// No restore: a finished book marked unread, which the reply accepting it does not list, opened
/// or not meanwhile, then listed again as being read.
#[test]
fn an_unread_of_an_unlisted_document_is_not_undone() {
    for (open, skipped_plan) in [(false, false), (true, false), (false, true), (true, true)] {
        let case = format!("open {open}, skipped plan {skipped_plan}");
        let open: &[&str] = if open { &["d"] } else { &[] };
        let (mut s, mut server) = finished(1);
        if skipped_plan {
            let before = s.docs.clone();
            hold(&mut s, 1, &before, &["d".to_string()]);
        }
        mark_unread(&mut s);
        let batch = send(&mut s);
        let mut unlisted = server.sync(&batch);
        unlisted.documents.clear();
        adopt(&mut s, &sent_ids(&batch), unlisted, &held(), open);
        assert!(s.queue.is_empty(), "{case}: {:?}", s.queue);
        if skipped_plan {
            // The state from before the unread comes back.
            confirm(&mut s, 1, &BTreeSet::from(["d".to_string()]));
        } else if !open.is_empty() {
            read_to(&mut s, LocalStatus::Reading, 0.2);
        }
        for _ in 0..3 {
            let batch = send(&mut s);
            assert!(
                batch.iter().all(|u| u.kind != Kind::MarkRead),
                "{case}: {batch:?}"
            );
            receive(&mut s, &mut server, &batch, &[]);
            assert!(reads(&s).is_empty(), "{case}: {:?}", s.queue);
        }
        assert_eq!(server.state.cycle, 2, "{case}");
        assert_ne!(server.state.status, "read", "{case}");
    }
}

/// A client in cycle 2, and the server restored to cycle 1.
fn restored(status: LocalStatus) -> (ClientState, Server) {
    let mut s = client(server_state(2, "reading", 0.1, 5, "w5"));
    s.docs.get_mut("d").unwrap().local.status = status;
    (s, Server::at(1, "reading", 0.5, 2, "other"))
}

#[test]
fn a_refused_unread_is_sent_again_with_the_pages_read_since() {
    for open in [false, true] {
        let open: &[&str] = if open { &["d"] } else { &[] };
        let (mut s, mut server) = restored(LocalStatus::Finished);
        mark_unread(&mut s);
        read_to(&mut s, LocalStatus::Reading, 0.2);
        let token = s.docs["d"].pending_cycle_token.clone();
        let refused = send(&mut s);
        read_to(&mut s, LocalStatus::Reading, 0.3);

        let plan = receive(&mut s, &mut server, &refused, open);
        assert!(plan.apply_status.is_empty(), "{plan:?}");
        assert!(plan.apply_position.is_empty(), "{plan:?}");
        assert_eq!(s.docs["d"].local.status, LocalStatus::Reading);
        assert_eq!(
            queued(&s),
            [
                (Kind::MarkUnread, Some(1)),
                (Kind::SetPosition, None),
                (Kind::SetPosition, None),
            ]
        );
        let q = &s.queue;
        let old = sent_ids(&refused);
        assert!(q.iter().all(|u| !old.contains(&u.id)));
        assert_eq!(q[0].new_cycle_token, token);
        assert_eq!(q[1].cycle_token, token);
        assert_eq!(q[1].position, Some(pos(0.2)));
        assert_eq!(q[2].position, Some(pos(0.3)));
        assert_eq!(q[1].prev_write_id, q[0].id);
        assert_eq!(q[2].prev_write_id, q[1].id);
        assert_eq!(s.docs["d"].last_write_id, q[2].id);

        let batch = send(&mut s);
        receive(&mut s, &mut server, &batch, open);
        assert_eq!(server.state.cycle, 2);
        assert_eq!(server.state.position.fraction, 0.3);
        assert_eq!(cycle(&s), Some(2));
        read_to(&mut s, LocalStatus::Reading, 0.4);
        settle(&mut s, &mut server);
        assert_eq!(server.state.position.fraction, 0.4);
    }
}

#[test]
fn a_refused_read_is_sent_again() {
    let (mut s, mut server) = restored(LocalStatus::Reading);
    read_to(&mut s, LocalStatus::Finished, 0.9);
    let refused = send(&mut s);
    let plan = receive(&mut s, &mut server, &refused, &[]);
    assert!(plan.apply_status.is_empty(), "{plan:?}");
    assert_eq!(s.docs["d"].local.status, LocalStatus::Finished);
    assert_eq!(reads(&s), [Some(1)], "{:?}", s.queue);
    let old = sent_ids(&refused);
    assert!(s.queue.iter().all(|u| !old.contains(&u.id)));
    settle(&mut s, &mut server);
    assert_eq!(server.state.status, "read");
    assert_eq!(server.state.position.fraction, 0.9);
}

/// Queued while the request was in flight, in the cycle the server no longer has.
#[test]
fn marks_made_during_the_sync_move_to_the_restored_cycle() {
    for unread in [false, true] {
        let (mut s, mut server) = restored(LocalStatus::Reading);
        let batch = send(&mut s);
        if unread {
            mark_unread(&mut s);
            read_to(&mut s, LocalStatus::Reading, 0.2);
        } else {
            read_to(&mut s, LocalStatus::Finished, 0.9);
        }
        receive(&mut s, &mut server, &batch, &[]);
        assert_eq!(s.queue[0].cycle, Some(1), "unread {unread}: {:?}", s.queue);
        settle(&mut s, &mut server);
        let (status, fraction) = if unread {
            ("reading", 0.2)
        } else {
            ("read", 0.9)
        };
        assert_eq!(server.state.status, status);
        assert_eq!(server.state.position.fraction, fraction);
    }
}

/// The server refuses the first unread, and absorbs the second, which cites a token it does not
/// know, into its current cycle.
#[test]
fn the_cycle_answered_for_an_unread_sent_again_is_not_adopted() {
    let (mut s, mut server) = restored(LocalStatus::Finished);
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.2);
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.4);
    let second = s.docs["d"].pending_cycle_token.clone();
    exchange(&mut s, &mut server);
    assert_eq!(s.queue.len(), 4, "{:?}", s.queue);
    assert_eq!(s.queue[3].cycle_token, second);
    assert_eq!(s.docs["d"].pending_cycle_token, second);

    let plan = exchange(&mut s, &mut server);
    assert!(plan.apply_position.is_empty(), "{plan:?}");
    assert!(s.queue.is_empty(), "{:?}", s.queue);
    assert_eq!(server.state.cycle, 3);
    assert_eq!(server.state.position.fraction, 0.4);
    assert_eq!(cycle(&s), Some(3));
    assert_eq!(s.docs["d"].local.position, Some(pos(0.4)));
}

/// The first reply is lost: the server has seen every ID of the batch.
#[test]
fn an_unread_refused_twice_over_is_sent_again() {
    let (mut s, mut server) = restored(LocalStatus::Finished);
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.2);
    let batch = send(&mut s);
    server.sync(&batch);
    exchange(&mut s, &mut server);
    settle(&mut s, &mut server);
    assert_eq!(server.state.cycle, 2);
    assert_eq!(server.state.position.fraction, 0.2);
}

/// Pages then reach the server, the "read" leaves once, and nothing else follows.
fn reading_goes_on(s: &mut ClientState, server: &mut Server) {
    for page in [0.6, 0.7] {
        read_to(s, LocalStatus::Reading, page);
        exchange(s, server);
        assert_eq!(server.state.position.fraction, page);
    }
    read_to(s, LocalStatus::Finished, 0.9);
    let mut left = Vec::new();
    for _ in 0..20 {
        let batch = send(s);
        left.extend(batch.iter().map(|u| u.kind.clone()));
        receive(s, server, &batch, &[]);
    }
    assert_eq!(left, [Kind::MarkRead, Kind::SetPosition]);
    assert_eq!(server.state.status, "read");
    assert_eq!(server.state.position.fraction, 0.9);
}

/// The refusal's reply is lost, and an unread made elsewhere brings the restored server to our
/// cycle: ours joins it.
#[test]
fn an_unread_refused_unnoticed_joins_the_one_made_elsewhere() {
    let (mut s, mut server) = restored(LocalStatus::Finished);
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.2);
    let batch = send(&mut s);
    server.sync(&batch);
    server.state = server_state(2, "unread", 0.0, 3, "other");
    settle(&mut s, &mut server);
    assert_eq!(server.state.cycle, 2);
    reading_goes_on(&mut s, &mut server);
}

/// A state saved by a version which dropped a refused unread and kept its token.
#[test]
fn a_token_left_without_its_unread_is_forgotten() {
    let mut s = client(server_state(1, "reading", 0.5, 2, "other"));
    let mut server = Server::at(1, "reading", 0.5, 2, "other");
    s.docs.get_mut("d").unwrap().pending_cycle_token = Some("never taken".into());
    exchange(&mut s, &mut server);
    reading_goes_on(&mut s, &mut server);
}

/// Made while a sync was in flight, then sent with its reply yet to come: the token stays, and
/// pages cite it. The document may be missing from the reply.
#[test]
fn the_token_of_an_unread_still_queued_is_kept() {
    for listed in [true, false] {
        let mut s = client(server_state(1, "reading", 0.5, 2, "other"));
        let mut server = Server::at(1, "reading", 0.5, 2, "other");
        let answer = |s: &mut ClientState, server: &mut Server, batch: &[Update]| {
            let mut reply = server.sync(batch);
            if !listed {
                reply.documents.clear();
            }
            adopt(s, &sent_ids(batch), reply, &held(), &["d"]);
        };

        let batch = send(&mut s);
        mark_unread(&mut s);
        let token = s.docs["d"].pending_cycle_token.clone();
        assert!(token.is_some());
        answer(&mut s, &mut server, &batch);
        assert_eq!(s.docs["d"].pending_cycle_token, token, "listed {listed}");

        let unread = send(&mut s);
        answer(&mut s, &mut server, &[]);
        assert_eq!(s.docs["d"].pending_cycle_token, token, "listed {listed}");
        read_to(&mut s, LocalStatus::Reading, 0.2);
        assert_eq!(s.queue.last().unwrap().cycle_token, token);

        // Its reply lost, it is sent again with the page.
        server.sync(&unread);
        settle(&mut s, &mut server);
        assert_eq!((server.state.cycle, cycle(&s)), (2, Some(2)));
        assert_eq!(server.state.position.fraction, 0.2);
    }
}

/// The state lost, the first sync finds the book open: nothing is adopted, and the server takes
/// no unread citing no cycle.
#[test]
fn an_unread_made_before_anything_was_adopted_is_not_sent_for_ever() {
    let mut s = ClientState::default();
    let mut server = Server::at(1, "reading", 0.5, 2, "other");
    let reply = server.sync(&[]);
    adopt(&mut s, &[], reply, &held(), &["d"]);
    read_to(&mut s, LocalStatus::Reading, 0.2);
    mark_unread(&mut s);
    settle(&mut s, &mut server);
    for page in [0.6, 0.7] {
        read_to(&mut s, LocalStatus::Reading, page);
        exchange(&mut s, &mut server);
        assert_eq!(server.state.position.fraction, page);
    }
    mark_unread(&mut s);
    settle(&mut s, &mut server);
    assert_eq!(
        (server.state.cycle, server.state.status.as_str()),
        (2, "unread")
    );
}

/// The refusal's reply is lost, and the book is marked unread and read elsewhere, in our cycle.
#[test]
fn a_reading_made_elsewhere_survives_an_unread_refused_unnoticed() {
    for page in [None, Some(0.2)] {
        let (mut s, mut server) = restored(LocalStatus::Finished);
        mark_unread(&mut s);
        if let Some(p) = page {
            read_to(&mut s, LocalStatus::Reading, p);
        }
        let batch = send(&mut s);
        server.sync(&batch);
        server.state = server_state(2, "reading", 0.6, 4, "other");
        settle(&mut s, &mut server);
        assert_eq!(
            (server.state.cycle, server.state.position.fraction),
            (2, 0.6),
            "page {page:?}"
        );
        read_to(&mut s, LocalStatus::Reading, 0.7);
        exchange(&mut s, &mut server);
        assert_eq!(
            (server.state.cycle, server.state.position.fraction),
            (2, 0.7),
            "page {page:?}"
        );
    }
}

#[test]
fn a_read_made_after_an_unread_refused_unnoticed_is_sent_again_once() {
    let (mut s, mut server) = restored(LocalStatus::Finished);
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Finished, 0.9);
    let batch = send(&mut s);
    server.sync(&batch);
    server.state = server_state(2, "unread", 0.0, 6, "other");
    exchange(&mut s, &mut server);
    let mut reads_left = 0;
    for _ in 0..20 {
        let batch = send(&mut s);
        reads_left += batch.iter().filter(|u| u.kind == Kind::MarkRead).count();
        receive(&mut s, &mut server, &batch, &[]);
    }
    assert_eq!(reads_left, 1);
    assert!(s.queue.is_empty(), "{:?}", s.queue);
    assert_eq!(
        (server.state.cycle, server.state.status.as_str()),
        (2, "read")
    );
}

/// The second unread cites the first's token: the server takes it into its cycle.
#[test]
fn a_page_followed_by_another_unread_is_not_sent_again() {
    let (mut s, mut server) = restored(LocalStatus::Finished);
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.7);
    let batch = send(&mut s);
    server.sync(&batch);
    server.state = server_state(2, "unread", 0.0, 6, "other");
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.3);
    exchange(&mut s, &mut server);
    assert!(s.queue.is_empty(), "{:?}", s.queue);
    assert_eq!(
        (server.state.cycle, server.state.position.fraction),
        (2, 0.3)
    );
}

/// The file missing for two syncs, nothing adopted: the second unread cites the first's token,
/// which is all that spares it cycle 0.
#[test]
fn a_second_unread_before_adoption_keeps_what_is_read_after_it() {
    let mut s = ClientState::default();
    let mut server = Server::at(1, "reading", 0.1, 2, "other");
    let missing = BTreeMap::new();
    let reply = server.sync(&[]);
    adopt(&mut s, &[], reply, &missing, &[]);
    read_to(&mut s, LocalStatus::Reading, 0.2);
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.9);
    let batch = send(&mut s);
    let reply = server.sync(&batch);
    adopt(&mut s, &sent_ids(&batch), reply, &missing, &[]);
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.4);
    settle(&mut s, &mut server);
    assert_eq!(server.state.position.fraction, 0.4);
    assert_eq!(s.docs["d"].local.position, Some(pos(0.4)));
}

/// A state saved by a version which kept the token of a dropped unread, a page read under it,
/// then the book marked unread and maybe read elsewhere.
#[test]
fn a_page_under_a_token_left_without_its_unread_spares_a_newer_reading() {
    for (status, there) in [("unread", 0.0), ("reading", 0.3)] {
        let mut s = client(server_state(1, "reading", 0.5, 2, "other"));
        let mut server = Server::at(2, status, there, 4, "elsewhere");
        s.docs.get_mut("d").unwrap().pending_cycle_token = Some("never taken".into());
        read_to(&mut s, LocalStatus::Reading, 0.8);
        settle(&mut s, &mut server);
        let now = &server.state;
        assert_eq!(
            (now.cycle, now.status.as_str(), now.position.fraction),
            (2, status, there)
        );
    }
}

/// Another device opened a newer cycle: our unread joins it.
#[test]
fn an_unread_absorbed_by_a_newer_cycle_is_not_sent_again() {
    let mut s = reading();
    let mut server = Server::at(3, "reading", 0.5, 7, "other");
    mark_unread(&mut s);
    read_to(&mut s, LocalStatus::Reading, 0.2);
    let batch = send(&mut s);
    server.sync(&batch);
    exchange(&mut s, &mut server);
    assert!(s.queue.is_empty(), "{:?}", s.queue);
    assert_eq!((server.state.cycle, cycle(&s)), (3, Some(3)));
}

/// Our write acknowledged, unappliable in the new version of the file, the book closed: its
/// revision is what shows the restore.
#[test]
fn a_write_unappliable_in_a_new_version_is_sent_back_after_a_restore() {
    let mut s = reading();
    read_to(&mut s, LocalStatus::Reading, 0.4);
    let ours = s.queue[0].id.clone();
    let held = BTreeMap::from([("d".to_string(), "v2".to_string())]);
    let reply = |rev, write: &str, file: &str| {
        let mut state = server_state(1, "reading", 0.4, rev, write);
        state.position.file = file.into();
        let mut d = doc("d", state);
        d.file = "v2".into();
        manifest(vec![d])
    };
    let sent = [ours.clone()];
    let acknowledged = reply(4, &ours, "v2");
    adopt_applying(&mut s, &sent, acknowledged, &held, &[], |_, _| false);
    assert!(s.queue.is_empty(), "{:?}", s.queue);

    let back = reply(3, "w0", "v1");
    adopt_applying(&mut s, &[], back, &held, &[], |_, _| false);
    assert_eq!(queued(&s), [(Kind::SetPosition, Some(1))]);
    assert_eq!(s.queue[0].position, Some(pos(0.4)));
    assert_eq!(s.queue[0].base_rev, 0);
}
