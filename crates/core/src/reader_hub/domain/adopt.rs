//! Adopting the server's reconciled reply.

use super::queue::{new_id, update};
use super::types::{
    Candidate, Choice, ClientState, DocState, Kind, LocalSnapshot, LocalStatus, Plan, Position,
    Reply, ServerDoc, Unconfirmed,
};
use std::collections::{BTreeMap, BTreeSet};

/// The files to download for `reply`: missing or held in an older version, except those of
/// the documents in `open`, replaced once closed.
pub fn downloads<'a>(
    reply: &'a Reply,
    held: &BTreeMap<String, String>,
    open: &[&str],
) -> Vec<&'a ServerDoc> {
    reply
        .documents
        .iter()
        .filter(|d| held.get(&d.id) != Some(&d.file) && !open.contains(&d.id.as_str()))
        .collect()
}

/// The position `reply` holds for the open document and `adopt` sets aside: written elsewhere
/// since the adopted one, in the same cycle and for the file held. None while a position of
/// ours is queued that the server has not seen.
pub fn candidate(
    state: &ClientState,
    sent: &[String],
    reply: &Reply,
    held: &BTreeMap<String, String>,
    open: Option<&str>,
) -> Option<Candidate> {
    let doc = reply
        .documents
        .iter()
        .find(|d| Some(d.id.as_str()) == open)?;
    let d = state.docs.get(&doc.id)?;
    let adopted = d.adopted.as_ref()?;
    let s = &doc.state;
    let unsent = state
        .queue
        .iter()
        .any(|u| u.document_id == doc.id && u.kind == Kind::SetPosition && !sent.contains(&u.id));
    let foreign = s.cycle == adopted.cycle
        && d.pending_cycle_token.is_none()
        && s.position_rev > adopted.position_rev
        && s.position_write_id != d.last_write_id
        && s.position.file == doc.file
        && held.get(&doc.id) == Some(&doc.file)
        && !unsent;
    foreign.then(|| Candidate {
        id: doc.id.clone(),
        position: s.position.clone(),
        position_rev: s.position_rev,
        write_id: s.position_write_id.clone(),
    })
}

/// Makes `c` the adopted position, whichever the choice, and drops the positions queued before
/// the answer. `Stay` forgets the local position, so that the next `record_local` sends the
/// current page over `c`; a document already finished only records it, and sends what comes
/// after. False, with no effect, if the state has moved past `c`.
pub fn answer(state: &mut ClientState, c: &Candidate, choice: Choice) -> bool {
    let Some(d) = state.docs.get_mut(&c.id) else {
        return false;
    };
    if d.pending_cycle_token.is_some() {
        return false;
    }
    let Some(adopted) = d
        .adopted
        .as_mut()
        .filter(|a| a.position_rev < c.position_rev)
    else {
        return false;
    };
    adopted.position = c.position.clone();
    adopted.position_rev = c.position_rev;
    adopted.position_write_id = c.write_id.clone();
    d.local.position = match choice {
        Choice::Go => Some(c.position.clone()),
        Choice::Stay => None,
    };
    state
        .queue
        .retain(|u| u.document_id != c.id || u.kind != Kind::SetPosition);
    true
}

/// `adopt_applying`, Plato able to go anywhere.
#[cfg(test)]
pub fn adopt(
    state: &mut ClientState,
    sent: &[String],
    reply: Reply,
    held: &BTreeMap<String, String>,
    open: &[&str],
) -> Plan {
    adopt_applying(state, sent, reply, held, open, |_, _| true)
}

/// Adopts the reconciled manifest the server answered the batch `sent` with. `held`: the
/// files on disk once the downloads are done.
///
/// Only what Plato will apply is adopted: a document whose current file is not held, or
/// that is in `open` (the reader would overwrite its state on close), keeps its adopted state, so
/// that its status and position are planned once it is held and closed. `applies` says whether
/// Plato can go to a position received for a document: one it can't is not adopted either, the
/// base staying so that pages read here don't overwrite it.
pub fn adopt_applying(
    state: &mut ClientState,
    sent: &[String],
    mut reply: Reply,
    held: &BTreeMap<String, String>,
    open: &[&str],
    mut applies: impl FnMut(&str, &Position) -> bool,
) -> Plan {
    let mut plan = Plan::default();
    // Documents with a status change queued or in this batch.
    let marked: BTreeSet<String> = state
        .queue
        .iter()
        .filter(|u| u.kind != Kind::SetPosition)
        .map(|u| u.document_id.clone())
        .collect();
    drop_answered(state, sent, &mut reply);
    state.tokens.extend(reply.tokens.clone());
    for u in &mut state.queue {
        if let Some(&n) = u.cycle_token.as_ref().and_then(|t| state.tokens.get(t)) {
            u.cycle = Some(n);
            u.cycle_token = None;
        }
    }

    for doc in &reply.documents {
        let id = &doc.id;
        let s = &doc.state;
        let queued = |position: bool| {
            state
                .queue
                .iter()
                .any(|u| &u.document_id == id && (u.kind == Kind::SetPosition) == position)
        };
        let (status_queued, position_queued) = (queued(false), queued(true));
        let d = state.docs.entry(id.clone()).or_insert_with(|| DocState {
            adopted: None,
            last_write_id: String::new(),
            local: LocalSnapshot {
                status: LocalStatus::New,
                position: None,
            },
            pending_cycle_token: None,
            awaits_reference: false,
        });
        // Our own unread: its cycle is ours, not a newer one.
        if let Some(&n) = d
            .pending_cycle_token
            .as_ref()
            .and_then(|t| state.tokens.get(t))
        {
            d.pending_cycle_token = None;
            if let Some(a) = &mut d.adopted {
                a.cycle = n;
            }
        }
        // With its unread gone, a token is never answered, and the server refuses what cites it.
        d.pending_cycle_token.take_if(|t| {
            let mut queue = state.queue.iter();
            !queue.any(|u| u.new_cycle_token.as_ref() == Some(t))
        });
        let mut prev = d.adopted.clone();
        let never_read = d.local.status == LocalStatus::New;
        // Turned "reading" by this reply, from unread or from an earlier cycle: no page read
        // here goes with that status, so the server's position must, whatever its revision.
        let mut started = false;
        let mut next = s.clone();
        let deferred = held.get(id) != Some(&doc.file) || open.contains(&id.as_str());
        if deferred && prev.is_none() {
            continue;
        }

        match &prev {
            Some(p) if status_queued || deferred => {
                // A restored server's earlier cycle is taken even then: it refuses a later one.
                next.cycle = p.cycle.min(s.cycle);
                next.status = p.status.clone();
            }
            _ => {
                let status = local_status(&s.status);
                let new_cycle = prev.as_ref().is_some_and(|p| s.cycle > p.cycle);
                started =
                    !position_queued && status == LocalStatus::Reading && (never_read || new_cycle);
                if new_cycle {
                    d.local = LocalSnapshot {
                        status,
                        position: None,
                    };
                    plan.apply_status.push((id.clone(), status));
                } else if status > d.local.status {
                    // Within a cycle the server's status only moves forward; a
                    // lagging "unread" is a "reading" not sent yet.
                    d.local.status = status;
                    plan.apply_status.push((id.clone(), status));
                }
            }
        }

        // Server restored from a backup: its cycle or its revisions went back, or a revision
        // came back to the same number for another write. The one adopted means nothing to it
        // any more. The cycle counts on its own: a pass over an open book adopts the server's
        // revision and keeps the later cycle.
        let restored_after = prev
            .as_ref()
            .filter(|p| {
                s.cycle < p.cycle
                    || s.position_rev < p.position_rev
                    || (s.position_rev == p.position_rev
                        && s.position_write_id != p.position_write_id)
            })
            .map(|p| p.position_rev);
        // The server holds our last write. From a backup, it may be older than a position
        // adopted from elsewhere since.
        let own = !d.last_write_id.is_empty()
            && s.position_write_id == d.last_write_id
            && (restored_after.is_none()
                || prev
                    .as_ref()
                    .is_some_and(|p| p.position_write_id == d.last_write_id));
        if let (Some(_), Some(p)) = (restored_after, &mut prev) {
            // Base 0: neither position is known to follow the other, the server keeps the
            // furthest. Between two cycles that says nothing: the later one, ours, wins.
            let base = if own || s.cycle < p.cycle {
                s.position_rev
            } else {
                0
            };
            p.position_rev = base;
            p.position_write_id = s.position_write_id.clone();
            for u in &mut state.queue {
                if &u.document_id == id && u.kind == Kind::SetPosition {
                    u.base_rev = base;
                }
            }
        }
        // Our position goes back to the restored server, if it was read here.
        let resend = restored_after.is_some()
            && !own
            && !position_queued
            && !never_read
            && !started
            && d.local.position.is_some();
        // The same place in another file: Plato kept the old file's offset and has to go there.
        let new_file = prev
            .as_ref()
            .is_some_and(|p| p.position.file != s.position.file);
        let adopt_position = if !started && own && !new_file {
            true
        } else if position_queued || resend {
            false
        } else if !started
            && !new_file
            && prev
                .as_ref()
                .is_some_and(|p| p.position_rev == s.position_rev)
        {
            true
        } else if deferred {
            false
        } else if !applies(id, &s.position) {
            eprintln!(
                "reader-hub: {id}: position not applied, spine {} fraction {:.4} at revision {}",
                s.position.spine, s.position.fraction, s.position_rev,
            );
            if prev.is_none() {
                next.position_rev = 0;
                next.position_write_id.clear();
            }
            // Once a page of the new file is recorded, the next ones are pages read there.
            let unplaced = new_file
                && d.local
                    .position
                    .as_ref()
                    .is_none_or(|p| p.file != s.position.file);
            d.awaits_reference |= (started || unplaced) && prev.is_some();
            false
        } else {
            plan.apply_position.push((id.clone(), s.position.clone()));
            d.local.position = Some(s.position.clone());
            d.awaits_reference = false;
            true
        };
        if let (false, Some(p)) = (adopt_position, &prev) {
            next.position = p.position.clone();
            // Our own write, acknowledged: its revision is what shows a later restore, even
            // while Plato can't go to its place in the new file.
            if !(own && new_file) {
                next.position_rev = p.position_rev;
                next.position_write_id = p.position_write_id.clone();
            }
        }
        d.adopted = Some(next);

        // "Read" here and not there, as after a restore, even one that moved no revision. A
        // later cycle there is another reading, which this "read" says nothing of.
        if d.local.status == LocalStatus::Finished
            && s.status != "read"
            && !marked.contains(id)
            && prev.as_ref().is_some_and(|p| s.cycle <= p.cycle)
        {
            eprintln!("reader-hub: {id}: restored server, \"read\" sent again");
            state.queue.push(update(d, id, Kind::MarkRead, None));
        }

        if let Some(rev) = restored_after {
            eprintln!(
                "reader-hub: {id}: restored server, revision {} after {rev}{}",
                s.position_rev,
                if started {
                    ", its position taken"
                } else if resend {
                    ", ours sent back"
                } else {
                    ""
                },
            );
        }
        if resend {
            let u = update(d, id, Kind::SetPosition, d.local.position.clone());
            d.last_write_id = u.id.clone();
            state.queue.push(u);
        }
    }

    let listed: BTreeSet<&str> = reply.documents.iter().map(|d| d.id.as_str()).collect();
    state
        .docs
        .retain(|id, _| listed.contains(id.as_str()) || open.contains(&id.as_str()));
    state.manifest = Some(reply);
    plan
}

/// Drops the updates of `sent`, which the server took or had no use for, except after a restore
/// to an earlier cycle: it refused the status changes of a later one, and what cites the token
/// of an unread so refused. Those stay, under new IDs since it ignores one it has seen, in its
/// cycle, like the updates queued since. The tokens of those unreads leave `reply`: the server
/// may have answered one of them with its own cycle.
///
/// So does a page of a listed document citing a token neither answered nor to be, unless an
/// unread follows it: it goes once, by the server's cycle number.
fn drop_answered(state: &mut ClientState, sent: &[String], reply: &mut Reply) {
    let mut renamed = BTreeMap::new();
    let mut refused = BTreeSet::new();
    let mut unread_later = BTreeSet::new();
    let mut before_an_unread = BTreeSet::new();
    for u in state.queue.iter().rev() {
        if u.kind == Kind::MarkUnread {
            unread_later.insert(&u.document_id);
        } else if unread_later.contains(&u.document_id) {
            before_an_unread.insert(u.id.clone());
        }
    }
    state.queue.retain_mut(|u| {
        let listed = reply.documents.iter().find(|d| d.id == u.document_id);
        let ahead = listed
            .map(|d| d.state.cycle)
            .filter(|&cycle| u.cycle.is_some_and(|n| n > cycle));
        u.cycle = ahead.or(u.cycle);
        if let Some(id) = renamed.get(&u.prev_write_id) {
            u.prev_write_id = String::clone(id);
        }
        if !sent.contains(&u.id) {
            return true;
        }
        let cites_refused = u.cycle_token.as_ref().is_some_and(|t| refused.contains(t));
        let lost = u.kind == Kind::SetPosition
            && !cites_refused
            && !before_an_unread.contains(&u.id)
            && u.cycle_token
                .as_ref()
                .is_some_and(|t| !reply.tokens.contains_key(t) && !state.tokens.contains_key(t));
        let by_number = listed.filter(|_| lost).map(|d| d.state.cycle);
        if let Some(cycle) = by_number {
            u.cycle = Some(cycle);
            u.cycle_token = None;
            // Its revision may be that of another write on a restored server.
            u.base_rev = 0;
        }
        // A position of a later cycle is not kept: the one read here goes back by itself.
        let again = (ahead.is_some() && u.kind != Kind::SetPosition)
            || cites_refused
            || by_number.is_some();
        if !again {
            return false;
        }
        if let Some(t) = &u.new_cycle_token {
            reply.tokens.remove(t);
            refused.insert(t.clone());
        }
        let id = new_id();
        if let Some(d) = state.docs.get_mut(&u.document_id) {
            if d.last_write_id == u.id {
                d.last_write_id = id.clone();
            }
        }
        eprintln!(
            "reader-hub: {}: {:?} refused, sent again",
            u.document_id, u.kind,
        );
        renamed.insert(std::mem::replace(&mut u.id, id.clone()), id);
        u.sent = false;
        true
    });
}

/// Remembers what `planned`, the documents of the plan `number`, were `before` it was adopted.
/// One a previous plan still holds keeps the older state, which is what Plato has.
pub fn hold<'a>(
    state: &mut ClientState,
    number: u32,
    before: &BTreeMap<String, DocState>,
    planned: impl IntoIterator<Item = &'a String>,
) {
    for id in planned {
        state
            .unconfirmed
            .entry(id.clone())
            .and_modify(|u| u.plan = number)
            .or_insert_with(|| Unconfirmed {
                plan: number,
                before: before.get(id).cloned(),
            });
    }
}

/// Plato took the plans up to `number`, but for the documents in `skipped`: those go back to
/// their earlier state, so that what was received for them is planned again. Returns them.
pub fn confirm(state: &mut ClientState, number: u32, skipped: &BTreeSet<String>) -> Vec<String> {
    let done: Vec<String> = state
        .unconfirmed
        .iter()
        .filter(|(_, u)| u.plan <= number)
        .map(|(id, _)| id.clone())
        .collect();
    let mut back = Vec::new();
    for id in done {
        let Some(u) = state.unconfirmed.remove(&id) else {
            continue;
        };
        if !skipped.contains(&id) {
            continue;
        }
        match u.before {
            Some(d) => state.docs.insert(id.clone(), d),
            None => state.docs.remove(&id),
        };
        back.push(id);
    }
    back
}

fn local_status(status: &str) -> LocalStatus {
    match status {
        "read" => LocalStatus::Finished,
        "reading" => LocalStatus::Reading,
        _ => LocalStatus::New,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::*;
    use super::super::queue::record_local;
    use super::super::types::{Choice, ClientState, LocalDoc, Position, ServerState};
    use super::*;

    #[test]
    fn ack_drops_only_sent_updates() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.1)));
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.3)));
        let all = ids(&s);
        let m = manifest(vec![doc("d", server_state(1, "read", 0.1, 3, "w0"))]);
        adopt(&mut s, &all[..1], m, &held(), &[]);
        assert_eq!(ids(&s), all[1..].to_vec());
    }

    #[test]
    fn updates_queued_during_flight_survive_ack() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.1)));
        let sent = ids(&s);
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.3)));
        let b = s.queue[1].id.clone();
        let m = manifest(vec![doc("d", server_state(1, "read", 0.1, 3, "w0"))]);
        adopt(&mut s, &sent, m, &held(), &[]);
        assert_eq!(ids(&s), vec![b]);
    }

    #[test]
    fn tokens_rewrite_pending_updates() {
        let mut s = reading();
        s.docs.get_mut("d").unwrap().pending_cycle_token = Some("tok".into());
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.3)));
        assert_eq!(s.queue[0].cycle_token.as_deref(), Some("tok"));
        let mut m = manifest(vec![doc("d", server_state(4, "unread", 0.0, 4, "u"))]);
        m.tokens.insert("tok".into(), 4);
        adopt(&mut s, &[], m, &held(), &[]);
        assert_eq!(s.queue[0].cycle, Some(4));
        assert_eq!(s.queue[0].cycle_token, None);
        assert_eq!(s.docs["d"].pending_cycle_token, None);
        assert_eq!(s.tokens["tok"], 4);
    }

    #[test]
    fn queued_field_is_not_adopted() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.1)));
        let m = manifest(vec![doc("d", server_state(1, "unread", 0.1, 3, "w0"))]);
        let plan = adopt(&mut s, &[], m, &held(), &[]);
        assert!(plan.apply_status.is_empty());
        assert_eq!(s.docs["d"].adopted.as_ref().unwrap().status, "reading");
        assert_eq!(s.docs["d"].local.status, LocalStatus::Finished);
    }

    #[test]
    fn own_write_is_adopted_silently() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.4)));
        let sent = ids(&s);
        let m = manifest(vec![doc("d", server_state(1, "reading", 0.4, 4, &sent[0]))]);
        let plan = adopt(&mut s, &sent, m, &held(), &[]);
        assert!(plan.apply_position.is_empty());
        assert_eq!(s.docs["d"].adopted.as_ref().unwrap().position_rev, 4);
    }

    #[test]
    fn foreign_position_is_applied() {
        let mut s = reading();
        let m = manifest(vec![doc("d", server_state(1, "reading", 0.7, 4, "other"))]);
        let plan = adopt(&mut s, &[], m, &held(), &[]);
        assert_eq!(plan.apply_position, vec![("d".to_string(), pos(0.7))]);
        assert_eq!(s.docs["d"].adopted.as_ref().unwrap().position_rev, 4);
        assert_eq!(s.docs["d"].local.position, Some(pos(0.7)));
    }

    #[test]
    fn open_document_is_planned_once_closed() {
        let mut s = reading();
        let m = manifest(vec![doc("d", server_state(2, "read", 0.7, 4, "other"))]);
        let plan = adopt(&mut s, &[], m.clone(), &held(), &["d"]);
        assert_eq!(plan, Plan::default());
        assert_eq!(s.docs["d"].adopted, reading().docs["d"].adopted);
        assert_eq!(s.docs["d"].local, reading().docs["d"].local);

        let plan = adopt(&mut s, &[], m, &held(), &[]);
        assert_eq!(
            plan.apply_status,
            vec![("d".to_string(), LocalStatus::Finished)]
        );
        assert_eq!(plan.apply_position, vec![("d".to_string(), pos(0.7))]);
        assert_eq!(s.docs["d"].adopted.as_ref().unwrap().cycle, 2);
    }

    #[test]
    fn only_the_documents_plato_skipped_go_back() {
        let mut before = reading().docs;
        before.insert("e".into(), before["d"].clone());
        let mut s = reading();
        s.docs = before.clone();
        let mut after = before["d"].clone();
        after.local.status = LocalStatus::Finished;
        for id in ["d", "e", "new"] {
            s.docs.insert(id.into(), after.clone());
        }
        let planned = ["d", "e", "new"].map(String::from);
        hold(&mut s, 1, &before, &planned);
        // Planned again before plan 1 was confirmed: that one leaves it pending.
        let current = s.docs.clone();
        hold(&mut s, 2, &current, &planned[1..2]);

        let e = BTreeSet::from(["e".to_string()]);
        confirm(&mut s, 1, &e);
        assert_eq!(s.docs["e"], after);
        assert_eq!(s.unconfirmed.keys().collect::<Vec<_>>(), ["e"]);
        assert_eq!(confirm(&mut s, 2, &e), ["e"]);
        assert_eq!(s.docs["e"], before["e"]);
        assert_eq!(s.docs["d"], after);
        assert!(s.unconfirmed.is_empty());

        hold(&mut s, 3, &before, &planned[2..]);
        confirm(&mut s, 3, &planned.iter().cloned().collect());
        assert!(!s.docs.contains_key("new"));
    }

    #[test]
    fn newer_cycle_resets_local() {
        let mut s = reading();
        let m = manifest(vec![doc("d", server_state(2, "unread", 0.0, 4, "other"))]);
        let plan = adopt(&mut s, &[], m, &held(), &[]);
        assert_eq!(plan.apply_status, vec![("d".to_string(), LocalStatus::New)]);
        assert_eq!(s.docs["d"].local.status, LocalStatus::New);
        assert_eq!(s.docs["d"].adopted.as_ref().unwrap().cycle, 2);
        // The next local change cites the new cycle.
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.0)));
        assert_eq!(s.queue[0].cycle, Some(2));
    }

    #[test]
    fn own_unread_is_not_a_newer_cycle() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::New, None));
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.2)));
        let unread = s.queue[0].clone();
        let mut m = manifest(vec![doc(
            "d",
            server_state(2, "unread", 0.0, 4, &unread.id),
        )]);
        m.tokens.insert(unread.new_cycle_token.clone().unwrap(), 2);
        let plan = adopt(&mut s, &[unread.id], m, &held(), &[]);
        assert!(plan.apply_status.is_empty());
        assert!(plan.apply_position.is_empty());
        assert_eq!(s.docs["d"].local.position, Some(pos(0.2)));
        assert_eq!(s.queue[0].cycle, Some(2));
    }

    #[test]
    fn restore_after_foreign_position_resends_approximate() {
        let mut s = reading();
        let mut foreign = server_state(1, "reading", 0.7, 4, "other");
        foreign.position.approximate = false;
        foreign.position.format = 2;
        adopt(&mut s, &[], manifest(vec![doc("d", foreign)]), &held(), &[]);
        let m = manifest(vec![doc("d", server_state(1, "reading", 0.05, 1, "old"))]);
        adopt(&mut s, &[], m, &held(), &[]);
        let p = s.queue[0].position.as_ref().unwrap();
        assert_eq!((p.format, p.approximate, p.fraction), (1, true, 0.7));
    }

    /// Doc "d" never read here, adopted unread at revision 3: its start was recorded as its
    /// position, as on a first sight.
    fn never_read() -> ClientState {
        let mut s = client(server_state(2, "unread", 0.0, 3, "u"));
        s.docs.get_mut("d").unwrap().local = LocalSnapshot {
            status: LocalStatus::New,
            position: Some(pos(0.0)),
        };
        s
    }

    /// Adopts a reply where another device is reading "d" at 50 %, in `cycle` at `rev`: the
    /// position is taken, nothing is sent back, and what is then read here is.
    fn assert_takes_their_position(mut s: ClientState, cycle: i64, rev: i64) {
        let m = manifest(vec![doc(
            "d",
            server_state(cycle, "reading", 0.5, rev, "other"),
        )]);
        let plan = adopt(&mut s, &[], m, &held(), &[]);
        assert_eq!(
            plan.apply_status,
            vec![("d".to_string(), LocalStatus::Reading)]
        );
        assert_eq!(plan.apply_position, vec![("d".to_string(), pos(0.5))]);
        assert!(s.queue.is_empty(), "{:?}", s.queue);

        record_local(&mut s, &local(LocalStatus::Reading, Some(0.5)));
        assert!(s.queue.is_empty(), "{:?}", s.queue);

        record_local(&mut s, &local(LocalStatus::Reading, Some(0.6)));
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue[0].position, Some(pos(0.6)));
        assert_eq!((s.queue[0].base_rev, s.queue[0].cycle), (rev, Some(cycle)));
    }

    #[test]
    fn restored_server_does_not_get_the_start_of_a_book_never_read() {
        assert_takes_their_position(never_read(), 2, 2);
    }

    #[test]
    fn restored_server_at_the_same_revision_gives_its_position() {
        assert_takes_their_position(never_read(), 2, 3);
    }

    #[test]
    fn restored_server_in_a_later_cycle_does_not_get_the_page_of_the_earlier_one() {
        assert_takes_their_position(reading(), 2, 2);
    }

    /// Nothing to restore, even while the server calls it unread too.
    #[test]
    fn restored_server_gets_no_position_of_a_book_never_read() {
        let mut s = never_read();
        let m = manifest(vec![doc("d", server_state(2, "unread", 0.0, 2, "old"))]);
        adopt(&mut s, &[], m, &held(), &[]);
        assert!(s.queue.is_empty(), "{:?}", s.queue);
    }

    /// Exchanges with a server restored to `server`, by reader-hub's rules (its
    /// `reconcile.go`), until the client has nothing left to send. `open`: the book is on
    /// screen for the first exchange only, and `read` is what Plato then reports on closing.
    /// Returns the positions applied.
    fn settle(
        s: &mut ClientState,
        server: &mut ServerState,
        open: bool,
        read: Option<Vec<LocalDoc>>,
    ) -> Vec<(String, Position)> {
        let mut applied = vec![];
        let mut read = read;
        for exchange in 0..4 {
            let sent = ids(s);
            for u in s.queue.iter().filter(|u| u.kind == Kind::SetPosition) {
                let position = u.position.clone().unwrap();
                let current = u.base_rev == server.position_rev
                    || (!u.prev_write_id.is_empty() && u.prev_write_id == server.position_write_id);
                if u.cycle == Some(server.cycle)
                    && (current || position.fraction > server.position.fraction)
                {
                    server.position = position;
                    server.position_rev += 1;
                    server.position_write_id = u.id.clone();
                }
            }
            let on_screen: &[&str] = if open && exchange == 0 { &["d"] } else { &[] };
            let m = manifest(vec![doc("d", server.clone())]);
            let plan = adopt(s, &sent, m, &held(), on_screen);
            applied.extend(plan.apply_position);
            if let Some(read) = read.take() {
                record_local(s, &read);
            }
        }
        assert!(s.queue.is_empty(), "{:?}", s.queue);
        let d = &s.docs["d"];
        assert_eq!(
            d.adopted.as_ref().unwrap().position_rev,
            server.position_rev
        );
        applied
    }

    /// Tracked at 10 % (revision 3), never opened here; another device went on to 80 % on the
    /// restored server.
    #[test]
    fn restored_server_keeps_a_further_position() {
        for rev in [2, 3] {
            let mut s = reading();
            let mut server = server_state(1, "reading", 0.8, rev, "other");
            let applied = settle(&mut s, &mut server, false, None);
            assert_eq!(server.position.fraction, 0.8, "revision {rev}");
            assert_eq!(applied, vec![("d".to_string(), pos(0.8))]);
        }
    }

    /// The backup holds our own last write, 30 %, but we had since adopted 80 % from elsewhere.
    #[test]
    fn restored_server_holding_our_last_write_gets_back_the_position_adopted_since() {
        let mut s = client(server_state(1, "reading", 0.8, 5, "other"));
        let d = s.docs.get_mut("d").unwrap();
        d.local.position = Some(pos(0.8));
        d.last_write_id = "ours".into();
        let mut server = server_state(1, "reading", 0.3, 4, "ours");
        let applied = settle(&mut s, &mut server, false, None);
        assert_eq!(server.position.fraction, 0.8);
        assert!(applied.is_empty(), "{applied:?}");
    }

    #[test]
    fn restored_server_gets_back_a_further_position() {
        for rev in [2, 3] {
            let mut s = reading();
            let mut server = server_state(1, "reading", 0.05, rev, "old");
            let applied = settle(&mut s, &mut server, false, None);
            assert_eq!(server.position.fraction, 0.1, "revision {rev}");
            assert!(applied.is_empty(), "{applied:?}");
        }
    }

    /// Never read here, on screen when the other reading arrives, then closed on its start.
    #[test]
    fn start_of_a_book_open_during_the_sync_does_not_replace_a_restored_position() {
        for rev in [2, 3] {
            let mut s = never_read();
            record_local(&mut s, &local(LocalStatus::New, None));
            let mut server = server_state(2, "reading", 0.5, rev, "other");
            let closed = local(LocalStatus::Reading, Some(0.0));
            let applied = settle(&mut s, &mut server, true, Some(closed));
            assert_eq!(server.position.fraction, 0.5, "revision {rev}");
            assert_eq!(applied, vec![("d".to_string(), pos(0.5))]);
        }
    }

    /// Never read here, opened and closed on its start before the restored server is seen.
    #[test]
    fn start_of_a_book_opened_offline_does_not_replace_a_restored_position() {
        let mut s = never_read();
        record_local(&mut s, &local(LocalStatus::New, None));
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.0)));
        let mut server = server_state(2, "reading", 0.5, 2, "other");
        let applied = settle(&mut s, &mut server, false, None);
        assert_eq!(server.position.fraction, 0.5);
        assert_eq!(applied, vec![("d".to_string(), pos(0.5))]);
    }

    /// The restored server is back in the cycle before the one read here: how far each went
    /// does not compare.
    #[test]
    fn restored_server_in_an_earlier_cycle_gets_back_the_later_reading() {
        let mut s = client(server_state(2, "reading", 0.1, 5, "w0"));
        let mut server = server_state(1, "read", 1.0, 3, "old");
        let applied = settle(&mut s, &mut server, false, None);
        assert_eq!(server.position.fraction, 0.1);
        assert!(applied.is_empty(), "{applied:?}");
    }

    #[test]
    fn own_unread_adopted_silently() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::New, None));
        let unread = s.queue[0].clone();
        let mut m = manifest(vec![doc(
            "d",
            server_state(2, "unread", 0.0, 4, &unread.id),
        )]);
        m.tokens.insert(unread.new_cycle_token.clone().unwrap(), 2);
        let plan = adopt(&mut s, &[unread.id], m, &held(), &[]);
        assert!(plan.apply_position.is_empty());
        assert!(plan.apply_status.is_empty());
        assert_eq!(s.docs["d"].adopted.as_ref().unwrap().position_rev, 4);
    }

    #[test]
    fn server_restore_resends_position() {
        let mut s = reading();
        s.docs.get_mut("d").unwrap().last_write_id = "w0".into();
        let m = manifest(vec![doc("d", server_state(1, "reading", 0.05, 1, "old"))]);
        let plan = adopt(&mut s, &[], m, &held(), &[]);
        assert!(plan.apply_position.is_empty());
        assert_eq!(s.queue.len(), 1);
        let u = &s.queue[0];
        assert_eq!(u.kind, Kind::SetPosition);
        assert_eq!(u.position, Some(pos(0.1)));
        assert_eq!((u.base_rev, u.prev_write_id.as_str()), (0, "w0"));
        assert_eq!(s.docs["d"].last_write_id, u.id);
        assert_eq!(s.docs["d"].adopted.as_ref().unwrap().position_rev, 0);
    }

    #[test]
    fn document_not_held_is_planned_once_it_is() {
        let mut s = ClientState::default();
        let m = manifest(vec![doc("d", server_state(1, "reading", 0.6, 4, "other"))]);
        let none = BTreeMap::new();
        let plan = adopt(&mut s, &[], m.clone(), &none, &[]);
        assert_eq!(plan, Plan::default());
        assert_eq!(s.docs["d"].adopted, None);

        let plan = adopt(&mut s, &[], m, &held(), &[]);
        assert_eq!(
            plan.apply_status,
            vec![("d".to_string(), LocalStatus::Reading)]
        );
        assert_eq!(plan.apply_position, vec![("d".to_string(), pos(0.6))]);
        // Plato now holds what was planned: nothing to send back.
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.6)));
        assert!(s.queue.is_empty(), "{:?}", s.queue);
    }

    #[test]
    fn new_version_not_held_keeps_adopted_state() {
        let mut s = reading();
        let mut d = doc("d", server_state(1, "read", 0.7, 4, "other"));
        d.file = "v2".into();
        let plan = adopt(&mut s, &[], manifest(vec![d.clone()]), &held(), &[]);
        assert_eq!(plan, Plan::default());
        assert_eq!(s.docs["d"].adopted, reading().docs["d"].adopted);
        assert_eq!(s.docs["d"].local, reading().docs["d"].local);

        let held = BTreeMap::from([("d".to_string(), "v2".to_string())]);
        let plan = adopt(&mut s, &[], manifest(vec![d]), &held, &[]);
        assert_eq!(
            plan.apply_status,
            vec![("d".to_string(), LocalStatus::Finished)]
        );
        assert_eq!(plan.apply_position, vec![("d".to_string(), pos(0.7))]);
    }

    #[test]
    fn downloads_skip_open_document() {
        let held = BTreeMap::from([
            ("old".to_string(), "v0".to_string()),
            ("gone".to_string(), "v0".to_string()),
            ("same".to_string(), "v1".to_string()),
        ]);
        let st = || server_state(1, "unread", 0.0, 0, "");
        let m = manifest(vec![doc("old", st()), doc("same", st()), doc("new", st())]);

        let ids = |open: &[&str]| -> Vec<&str> {
            downloads(&m, &held, open)
                .iter()
                .map(|d| d.id.as_str())
                .collect()
        };
        assert_eq!(ids(&[]), ["old", "new"]);
        assert_eq!(ids(&["old"]), ["new"]);

        let mut s = ClientState::default();
        adopt(&mut s, &[], m.clone(), &held, &[]);
        assert_eq!(s.manifest, Some(m));
    }

    /// The server's reply carrying another device's write at revision 4.
    fn foreign(fraction: f64) -> Reply {
        manifest(vec![doc(
            "d",
            server_state(1, "reading", fraction, 4, "other"),
        )])
    }

    fn found(s: &ClientState, reply: &Reply) -> Option<Candidate> {
        candidate(s, &[], reply, &held(), Some("d"))
    }

    #[test]
    fn foreign_position_is_a_candidate() {
        assert_eq!(
            found(&reading(), &foreign(0.5)),
            Some(Candidate {
                id: "d".into(),
                position: pos(0.5),
                position_rev: 4,
                write_id: "other".into(),
            })
        );
    }

    #[test]
    fn candidate_can_be_behind() {
        assert!(found(&reading(), &foreign(0.05)).is_some());
    }

    #[test]
    fn no_candidate_without_a_foreign_position() {
        let at = |rev, write| manifest(vec![doc("d", server_state(1, "reading", 0.5, rev, write))]);
        let mut s = reading();
        s.docs.get_mut("d").unwrap().last_write_id = "mine".into();
        assert_eq!(found(&s, &at(3, "other")), None, "same revision");
        assert_eq!(found(&s, &at(4, "mine")), None, "own write");
        assert_eq!(found(&s, &at(2, "other")), None, "lower revision");
        assert_eq!(
            candidate(&s, &[], &foreign(0.5), &held(), None),
            None,
            "closed"
        );
        s.docs.get_mut("d").unwrap().adopted = None;
        assert_eq!(found(&s, &foreign(0.5)), None, "never adopted");
    }

    #[test]
    fn no_candidate_in_a_new_cycle() {
        let m = manifest(vec![doc("d", server_state(2, "reading", 0.5, 4, "other"))]);
        assert_eq!(found(&reading(), &m), None);
        let mut s = reading();
        s.docs.get_mut("d").unwrap().pending_cycle_token = Some("tok".into());
        assert_eq!(found(&s, &foreign(0.5)), None);
    }

    #[test]
    fn no_candidate_for_another_file() {
        let mut m = foreign(0.5);
        m.documents[0].state.position.file = "v0".into();
        assert_eq!(found(&reading(), &m), None);
        let mut m = foreign(0.5);
        m.documents[0].file = "v2".into();
        m.documents[0].state.position.file = "v2".into();
        assert_eq!(found(&reading(), &m), None);
    }

    #[test]
    fn candidate_ignores_only_sent_positions() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.3)));
        let m = foreign(0.5);
        assert!(candidate(&s, &ids(&s), &m, &held(), Some("d")).is_some());
        assert_eq!(found(&s, &m), None);
    }

    #[test]
    fn candidate_returns_until_answered() {
        let mut s = reading();
        adopt(&mut s, &[], foreign(0.5), &held(), &["d"]);
        assert!(found(&s, &foreign(0.5)).is_some());
    }

    #[test]
    fn go_adopts_the_position() {
        let mut s = reading();
        let c = found(&s, &foreign(0.5)).unwrap();
        assert!(answer(&mut s, &c, Choice::Go));
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.5)));
        assert_eq!(s.docs["d"].adopted.as_ref().unwrap().position_rev, 4);
        assert!(s.queue.is_empty(), "{:?}", s.queue);
    }

    #[test]
    fn stay_resends_the_current_page() {
        let mut s = reading();
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.2)));
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.1)));
        let c = candidate(&s, &ids(&s), &foreign(0.5), &held(), Some("d")).unwrap();
        assert!(answer(&mut s, &c, Choice::Stay));
        record_local(&mut s, &local(LocalStatus::Reading, Some(0.1)));
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue[0].position, Some(pos(0.1)));
        assert_eq!(s.queue[0].base_rev, 4);
    }

    #[test]
    fn late_answer_does_nothing() {
        let c = found(&reading(), &foreign(0.5)).unwrap();
        let newer = client(server_state(1, "reading", 0.1, 5, "w1"));
        let mut unread = reading();
        record_local(&mut unread, &local(LocalStatus::New, None));
        for before in [newer, unread] {
            let mut s = before.clone();
            assert!(!answer(&mut s, &c, Choice::Go));
            assert_eq!(s, before);
        }
    }

    #[test]
    fn adopt_defers_every_open_document() {
        let mut s = reading();
        let other = s.docs["d"].clone();
        s.docs.insert("e".into(), other);
        let st = || server_state(1, "read", 0.7, 4, "other");
        let m = manifest(vec![doc("d", st()), doc("e", st())]);
        let mut held = held();
        held.insert("e".into(), "v1".into());
        let plan = adopt(&mut s, &[], m, &held, &["d", "e"]);
        assert_eq!(plan, Plan::default());
    }

    #[test]
    fn answering_twice_does_nothing() {
        let mut s = reading();
        let c = found(&s, &foreign(0.5)).unwrap();
        assert!(answer(&mut s, &c, Choice::Stay));
        let before = s.clone();
        assert!(!answer(&mut s, &c, Choice::Go));
        assert_eq!(s, before);
    }

    #[test]
    fn answer_drops_only_the_positions_of_its_document() {
        let mut s = reading();
        let other = s.docs["d"].clone();
        s.docs.insert("e".into(), other);
        record_local(&mut s, &local(LocalStatus::Finished, Some(0.3)));
        let mut e = local(LocalStatus::Reading, Some(0.2));
        e[0].id = "e".into();
        record_local(&mut s, &e);
        let c = candidate(&s, &ids(&s), &foreign(0.5), &held(), Some("d")).unwrap();
        assert!(answer(&mut s, &c, Choice::Go));
        let left: Vec<_> = s
            .queue
            .iter()
            .map(|u| (u.document_id.as_str(), u.kind.clone()))
            .collect();
        assert_eq!(left, [("d", Kind::MarkRead), ("e", Kind::SetPosition)]);
    }

    #[test]
    fn adopt_keeps_every_open_document_missing_from_the_reply() {
        let mut s = reading();
        let other = s.docs["d"].clone();
        s.docs.insert("e".into(), other);
        adopt(&mut s, &[], manifest(vec![]), &held(), &["d", "e"]);
        assert_eq!(s.docs.keys().collect::<Vec<_>>(), ["d", "e"]);
    }
}
