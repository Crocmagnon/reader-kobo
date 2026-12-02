//! The Wi-Fi event handling shared by the device and the emulator, around the pure `wifi`
//! manager. Each binary keeps its hardware part: carrying out the actions and reading its radio.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, Thread};
use std::time::Duration;
use crate::view::Event;
use crate::wifi::Radio;

const POLL_INTERVAL: Duration = Duration::from_secs(3);

/// Follows the manager's radio: reports its changes, and has `WifiPoll` sent every 3 s while it
/// is not off. Off, there is no state to read and nothing to switch off, so the loop sleeps.
pub struct RadioWatch {
    radio: Radio,
    polling: Arc<AtomicBool>,
    poller: Thread,
}

impl RadioWatch {
    pub fn new(radio: Radio, hub: Sender<Event>) -> Self {
        let polling = Arc::new(AtomicBool::new(radio != Radio::Off));
        let on = polling.clone();
        let poller = thread::spawn(move || loop {
            if !on.load(Ordering::SeqCst) {
                thread::park();
            } else if hub.send(Event::WifiPoll).is_ok() {
                thread::sleep(POLL_INTERVAL);
            } else {
                break;
            }
        }).thread().clone();
        RadioWatch { radio, polling, poller }
    }

    /// Whether `radio`, the manager's, changed since the last call.
    pub fn changed(&mut self, radio: Radio) -> bool {
        if radio == self.radio {
            return false;
        }
        self.radio = radio;
        self.polling.store(radio != Radio::Off, Ordering::SeqCst);
        self.poller.unpark();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn polls_only_while_the_radio_is_not_off() {
        let short = Duration::from_millis(100);
        let (tx, rx) = mpsc::channel();
        let mut watch = RadioWatch::new(Radio::Off, tx);
        assert!(rx.recv_timeout(short).is_err());
        assert!(!watch.changed(Radio::Off));
        assert!(watch.changed(Radio::On));
        assert!(matches!(rx.recv_timeout(Duration::from_secs(1)), Ok(Event::WifiPoll)));
        assert!(watch.changed(Radio::Off));
        // The poll in flight sleeps out its interval, then the loop stops.
        assert!(rx.recv_timeout(POLL_INTERVAL + short).is_err());
    }
}
