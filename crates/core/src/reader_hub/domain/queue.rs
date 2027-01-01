//! Turning local reading-state changes into queued updates.

use super::types::{
    ClientState, DocState, Kind, LocalDoc, LocalSnapshot, LocalStatus, Position, SaveResult, Update,
};

/// Queues `url` to be saved to Readeck by the next sync.
/// A link already waiting is not queued twice (a second tap would create a duplicate bookmark).
pub fn record_save(state: &mut ClientState, url: &str) {
    state
        .pending_links
        .entry(url.to_string())
        .or_insert_with(new_id);
}

/// Drops the saves the server answered; returns why the refused ones were.
pub fn ack_saves(state: &mut ClientState, results: &[SaveResult]) -> Vec<String> {
    state
        .pending_links
        .retain(|_, id| !results.iter().any(|r| r.id == *id));
    results.iter().filter_map(|r| r.error.clone()).collect()
}

/// Marks the queue as leaving in a request; returns the IDs not marked before.
pub fn mark_sent(state: &mut ClientState) -> Vec<String> {
    let unsent = state.queue.iter_mut().filter(|u| !u.sent);
    unsent
        .map(|u| {
            u.sent = true;
            u.id.clone()
        })
        .collect()
}

/// Takes back the marks of a request the server cannot have applied.
pub fn unmark_sent(state: &mut ClientState, ids: &[String]) {
    for u in state.queue.iter_mut().filter(|u| ids.contains(&u.id)) {
        u.sent = false;
    }
}

/// Queues the updates that bring the server to Plato's view of `docs`.
pub fn record_local(state: &mut ClientState, docs: &[LocalDoc]) {
    for l in docs {
        let Some(d) = state.docs.get_mut(&l.id) else {
            continue;
        };
        let old = d.local.status;
        if l.status == LocalStatus::Finished && old != LocalStatus::Finished {
            state.queue.push(update(d, &l.id, Kind::MarkRead, None));
        } else if (old == LocalStatus::Finished && l.status != LocalStatus::Finished)
            || (old == LocalStatus::Reading && l.status == LocalStatus::New)
        {
            let token = new_id();
            let mut u = update(d, &l.id, Kind::MarkUnread, None);
            u.new_cycle_token = Some(token.clone());
            // The server records the unread as the position's last write.
            d.last_write_id = u.id.clone();
            d.pending_cycle_token = Some(token);
            // The unread restarts the position from the start: any position Plato reports is
            // sent after it.
            d.local.position = None;
            state.queue.push(u);
        }
        // A finished document's position is sent once it moves from a known page: neither its
        // start, which stands for no position, nor a page of another file says it was read there.
        let still = l.status == LocalStatus::Finished
            && (l.position.as_ref().is_some_and(is_start)
                || (old == LocalStatus::Finished
                    && !d.local.position.as_ref().is_some_and(|known| {
                        !is_start(known)
                            && l.position.as_ref().is_some_and(|p| p.file == known.file)
                    })));
        let reference = d.awaits_reference && l.position.is_some();
        if reference || l.status == LocalStatus::New {
            d.awaits_reference = false;
        }
        if l.status != LocalStatus::New
            && !reference
            && !still
            && l.position.is_some()
            && l.position != d.local.position
        {
            let mut u = update(d, &l.id, Kind::SetPosition, l.position.clone());
            // The last one: a restored server can leave several.
            let unsent = state.queue.iter_mut().rev().find(|q| {
                q.document_id == l.id
                    && !q.sent
                    && q.kind == Kind::SetPosition
                    && q.cycle == u.cycle
                    && q.cycle_token == u.cycle_token
            });
            if let Some(q) = unsent {
                u.base_rev = q.base_rev;
                u.prev_write_id = q.prev_write_id.clone();
                *q = u.clone();
            } else {
                state.queue.push(u.clone());
            }
            d.last_write_id = u.id;
        }
        // A document marked New has no reading position, whatever offset Plato reports.
        // A page that can't be converted, its file being damaged, leaves the last one known: it
        // is not sent again as a page turned to once the file reads.
        let position = l.position.clone().or_else(|| d.local.position.take());
        d.local = LocalSnapshot {
            status: l.status,
            position: position.filter(|_| l.status != LocalStatus::New),
        };
    }
}

pub(super) fn is_start(p: &Position) -> bool {
    p.spine == 0 && p.fraction == 0.0
}

pub(super) fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A new update for `d`, citing its current cycle, base revision and last write.
pub(super) fn update(d: &DocState, id: &str, kind: Kind, position: Option<Position>) -> Update {
    let (cycle, cycle_token) = match &d.pending_cycle_token {
        Some(t) => (None, Some(t.clone())),
        None => (Some(d.adopted.as_ref().map_or(0, |a| a.cycle)), None),
    };
    Update {
        id: new_id(),
        document_id: id.to_string(),
        cycle,
        cycle_token,
        kind,
        // Every position the client sends is a format-1 approximation,
        // whatever it was copied from.
        position: position.map(|p| Position {
            format: 1,
            approximate: true,
            ..p
        }),
        new_cycle_token: None,
        base_rev: d.adopted.as_ref().map_or(0, |a| a.position_rev),
        prev_write_id: d.last_write_id.clone(),
        sent: false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::*;
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn finishing_queues_mark_read() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.1)));
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue[0].kind, Kind::MarkRead);
        assert_eq!(s.queue[0].cycle, Some(1));
        assert_eq!(s.docs["d"].local.status, LocalStatus::Finished);
    }

    #[test]
    fn marking_new_queues_unread_with_token() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::New, None));
        let unread = s.queue[0].clone();
        assert_eq!(unread.kind, Kind::MarkUnread);
        assert_eq!(unread.cycle, Some(1));
        let token = unread.new_cycle_token.clone().unwrap();
        assert_eq!(s.docs["d"].pending_cycle_token.as_ref(), Some(&token));
        assert_eq!(s.docs["d"].local.position, None);

        record_local(&mut s, &local(LocalStatus::Reading, Some(0.2)));
        let set = &s.queue[1];
        assert_eq!(set.kind, Kind::SetPosition);
        assert_eq!(set.cycle, None);
        assert_eq!(set.cycle_token.as_ref(), Some(&token));
    }

    #[test]
    fn reading_a_finished_document_sends_its_new_cycle_position() {
        let kinds = |s: &ClientState| s.queue.iter().map(|u| u.kind.clone()).collect::<Vec<_>>();
        // Marked unread and opened again before the sync read it as new: the start follows the
        // unread in its cycle.
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Finished, None));
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.0)));
        assert_eq!(
            kinds(&s),
            vec![Kind::MarkRead, Kind::MarkUnread, Kind::SetPosition]
        );
        assert_eq!(s.queue[2].position, Some(pos(0.0)));
        assert_eq!(s.queue[2].cycle_token, s.queue[1].new_cycle_token);
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.0)));
        assert_eq!(s.queue.len(), 3);

        // A few pages read by then: that position is sent, not dropped.
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Finished, None));
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.3)));
        assert_eq!(
            kinds(&s),
            vec![Kind::MarkRead, Kind::MarkUnread, Kind::SetPosition]
        );
        assert_eq!(s.queue[2].position, Some(pos(0.3)));
    }

    #[test]
    fn a_finished_document_sends_only_a_page_turned_to() {
        // As the library holds it after finishing here or elsewhere: no position known, or the
        // start. The page it reopens on is not a page turned to.
        for known in [None, Some(0.0)] {
            let mut s = reading();
            let d = s.docs.get_mut("d").unwrap();
            d.local = LocalSnapshot {
                status: LocalStatus::Finished,
                position: known.map(pos),
            };
            record_local(&mut s, &local(LocalStatus::Finished, Some(1.0)));
            record_local(&mut s, &local(LocalStatus::Finished, Some(1.0)));
            assert_eq!(s.queue, vec![], "{known:?}");

            record_local(&mut s, &local(LocalStatus::Finished, Some(0.8)));
            assert_eq!(s.queue.len(), 1);
            assert_eq!(s.queue[0].kind, Kind::SetPosition);
            assert_eq!(s.queue[0].position, Some(pos(0.8)));
            assert_eq!(s.docs["d"].local.status, LocalStatus::Finished);
        }

        // Marked read without ever being opened here.
        let mut s = reading();
        s.docs.get_mut("d").unwrap().local.position = None;
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.0)));
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue[0].kind, Kind::MarkRead);
    }

    #[test]
    fn a_finished_document_closed_at_its_start_is_not_then_sent_at_its_end() {
        // Closed at the start, it reopens on its last page.
        let mut s = reading();
        s.docs.get_mut("d").unwrap().local = LocalSnapshot {
            status: LocalStatus::Finished,
            position: Some(pos(0.5)),
        };
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.0)));
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.99)));
        assert_eq!(s.queue, vec![]);
    }

    #[test]
    fn position_change_queues_set_position_with_base_and_prev() {
        let mut s = reading();
        s.docs.get_mut("d").unwrap().last_write_id = "w0".into();
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.4)));
        let u = &s.queue[0];
        assert_eq!(u.kind, Kind::SetPosition);
        assert_eq!(u.position, Some(pos(0.4)));
        assert_eq!(u.base_rev, 3);
        assert_eq!(u.prev_write_id, "w0");
        assert_eq!(u.cycle, Some(1));
        assert_eq!(s.docs["d"].last_write_id, u.id);
        assert_eq!(s.docs["d"].local.position, Some(pos(0.4)));

        record_local(&mut s, &local(LocalStatus::Reading, Some(0.4)));
        assert_eq!(s.queue.len(), 1, "unchanged position queues nothing");
    }

    #[test]
    fn unsent_positions_coalesce() {
        let mut s = reading();
        s.docs.get_mut("d").unwrap().last_write_id = "w0".into();
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.4)));
        let first = s.queue[0].clone();
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.5)));
        assert_eq!(s.queue.len(), 1);
        let u = &s.queue[0];
        assert_ne!(u.id, first.id);
        assert_eq!(u.position, Some(pos(0.5)));
        assert_eq!((u.base_rev, u.prev_write_id.as_str()), (3, "w0"));
        assert_eq!(s.docs["d"].last_write_id, u.id);
    }

    #[test]
    fn a_sent_position_is_not_coalesced() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.4)));
        let sent = mark_sent(&mut s);
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.5)));
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.2)));
        assert_eq!(s.queue.len(), 2);
        assert_eq!(s.queue[1].position, Some(pos(0.2)));
        assert_eq!(s.queue[1].prev_write_id, sent[0]);
        assert_eq!(s.queue[1].base_rev, 3);
    }

    #[test]
    fn a_page_turned_replaces_the_latest_of_the_unsent_positions() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.4)));
        let sent = mark_sent(&mut s);
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.6)));
        unmark_sent(&mut s, &sent);
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.5)));
        let positions: Vec<_> = s.queue.iter().map(|u| u.position.clone()).collect();
        assert_eq!(positions, [Some(pos(0.4)), Some(pos(0.5))]);
        assert_eq!(s.queue[1].prev_write_id, sent[0]);
    }

    #[test]
    fn a_link_already_queued_is_not_queued_again() {
        let mut s = ClientState::default();
        record_save(&mut s, "https://a.example/1");
        record_save(&mut s, "https://a.example/1");
        record_save(&mut s, "https://a.example/2");
        assert_eq!(s.pending_links.len(), 2);
    }

    #[test]
    fn saves_queue_until_answered() {
        let mut s = ClientState::default();
        record_save(&mut s, "https://a.example/1");
        record_save(&mut s, "https://a.example/2");
        record_save(&mut s, "https://a.example/3");
        let urls: Vec<_> = s.pending_links.keys().map(String::as_str).collect();
        assert_eq!(
            urls,
            [
                "https://a.example/1",
                "https://a.example/2",
                "https://a.example/3"
            ]
        );
        let id = |u: &str| s.pending_links[u].clone();
        let (one, two, three) = (
            id("https://a.example/1"),
            id("https://a.example/2"),
            id("https://a.example/3"),
        );
        assert_ne!(one, two);
        assert!(uuid::Uuid::parse_str(&one).is_ok());
        let refused = ack_saves(
            &mut s,
            &[
                SaveResult {
                    id: one,
                    error: None,
                },
                SaveResult {
                    id: two,
                    error: Some("Lien non pris en charge".into()),
                },
            ],
        );
        assert_eq!(refused, ["Lien non pris en charge"]);
        // Absent from the reply: not handled yet, sent again next time.
        assert_eq!(
            s.pending_links,
            BTreeMap::from([("https://a.example/3".to_string(), three)])
        );
        assert!(ack_saves(&mut s, &[]).is_empty());
        assert_eq!(s.pending_links.len(), 1);
    }

    #[test]
    fn new_document_offset_is_not_a_position() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::New, Some(0.3)));
        assert_eq!(s.docs["d"].local.position, None);
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.3)));
        let last = s.queue.last().unwrap();
        assert_eq!(last.kind, Kind::SetPosition);
        assert_eq!(last.position, Some(pos(0.3)));
    }
}
