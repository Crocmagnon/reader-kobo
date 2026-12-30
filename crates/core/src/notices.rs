//! What the notification banners show, and until when. No clock nor view of its own.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const DURATION: Duration = Duration::from_secs(4);
/// A message's duration once another one waits for its place.
pub const SHORT_DURATION: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Notices {
    message: Option<(String, Instant)>,
    waiting: VecDeque<String>,
    /// Light or warmth level; `None` until `advance` first shows it.
    level: Option<(String, Option<Instant>)>,
}

impl Notices {
    /// Queues a message, unless it is shown or waiting already.
    pub fn push(&mut self, text: String) {
        if self.message() != Some(text.as_str()) && !self.waiting.contains(&text) {
            self.waiting.push_back(text);
        }
    }

    pub fn show_level(&mut self, text: String) {
        self.level = Some((text, None));
    }

    /// Drops every message for this one.
    pub fn replace_all(&mut self, text: String) {
        self.clear_messages();
        self.push(text);
    }

    /// Retires what has expired and shows the next message. `true` when a banner starts or
    /// changes: it is then to be looked at again after its durations.
    pub fn advance(&mut self, now: Instant) -> bool {
        let duration = if self.waiting.is_empty() {
            DURATION
        } else {
            SHORT_DURATION
        };
        if self
            .message
            .as_ref()
            .is_some_and(|(_, since)| now.duration_since(*since) >= duration)
        {
            self.message = None;
        }
        let mut started = false;
        if self.message.is_none() {
            self.message = self.waiting.pop_front().map(|text| (text, now));
            started = self.message.is_some();
        }
        match self.level {
            Some((_, ref mut since @ None)) => {
                *since = Some(now);
                started = true;
            }
            Some((_, Some(since))) if now.duration_since(since) >= DURATION => self.level = None,
            _ => (),
        }
        started
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_ref().map(|(text, _)| text.as_str())
    }

    pub fn level(&self) -> Option<&str> {
        self.level.as_ref().map(|(text, _)| text.as_str())
    }

    pub fn clear(&mut self) {
        self.clear_messages();
        self.level = None;
    }

    fn clear_messages(&mut self) {
        self.message = None;
        for text in self.waiting.drain(..) {
            eprintln!("Never shown: {text}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    fn notices(texts: &[&str], start: Instant) -> Notices {
        let mut notices = Notices::default();
        for text in texts {
            notices.push(text.to_string());
        }
        notices.advance(start);
        notices
    }

    #[test]
    fn a_lone_message_lasts_4_s() {
        let t = Instant::now();
        let mut n = notices(&["a"], t);
        assert_eq!(n.message(), Some("a"));
        assert!(!n.advance(at(t, 3900)));
        assert_eq!(n.message(), Some("a"));
        assert!(!n.advance(at(t, 4000)));
        assert_eq!(n.message(), None);
    }

    #[test]
    fn messages_take_turns() {
        let t = Instant::now();
        let mut n = notices(&["a", "b", "c"], t);
        assert_eq!(n.message(), Some("a"));
        assert!(!n.advance(at(t, 1900)));
        assert!(n.advance(at(t, 2000)));
        assert_eq!(n.message(), Some("b"));
        assert!(n.advance(at(t, 4000)));
        assert_eq!(n.message(), Some("c"));
        assert!(!n.advance(at(t, 7900)));
        assert_eq!(n.message(), Some("c"));
        n.advance(at(t, 8000));
        assert_eq!(n.message(), None);
    }

    #[test]
    fn a_waiting_message_leaves_the_shown_one_2_s() {
        let t = Instant::now();
        let mut n = notices(&["a"], t);
        n.push("b".to_string());
        assert!(!n.advance(at(t, 1000)));
        assert_eq!(n.message(), Some("a"));
        assert!(n.advance(at(t, 2000)));
        assert_eq!(n.message(), Some("b"));

        let mut n = notices(&["a"], t);
        n.push("b".to_string());
        assert!(n.advance(at(t, 3000)));
        assert_eq!(n.message(), Some("b"));
    }

    #[test]
    fn a_message_shown_or_waiting_is_not_added_again() {
        let t = Instant::now();
        let mut n = notices(&["a", "b"], t);
        n.push("a".to_string());
        n.push("b".to_string());
        n.advance(at(t, 2000));
        assert_eq!(n.message(), Some("b"));
        n.advance(at(t, 6000));
        assert_eq!(n.message(), None);
    }

    #[test]
    fn a_level_replaces_the_previous_one_beside_the_message() {
        let t = Instant::now();
        let mut n = notices(&["a"], t);
        n.show_level("1".to_string());
        assert!(n.advance(at(t, 1000)));
        assert_eq!((n.message(), n.level()), (Some("a"), Some("1")));
        n.show_level("2".to_string());
        assert!(n.advance(at(t, 3000)));
        assert_eq!((n.message(), n.level()), (Some("a"), Some("2")));
        n.advance(at(t, 6900));
        assert_eq!((n.message(), n.level()), (None, Some("2")));
        n.advance(at(t, 7000));
        assert_eq!(n.level(), None);
    }

    #[test]
    fn replace_all_drops_the_message_and_the_queue() {
        let t = Instant::now();
        let mut n = notices(&["a", "b"], t);
        n.replace_all("restart".to_string());
        assert!(n.advance(at(t, 100)));
        assert_eq!(n.message(), Some("restart"));
        n.advance(at(t, 4100));
        assert_eq!(n.message(), None);
    }

    #[test]
    fn clear_empties_both_banners_and_the_queue() {
        let t = Instant::now();
        let mut n = notices(&["a", "b"], t);
        n.show_level("1".to_string());
        n.advance(t);
        n.clear();
        assert_eq!((n.message(), n.level()), (None, None));
        assert!(!n.advance(at(t, 100)));
        assert_eq!((n.message(), n.level()), (None, None));
    }
}
