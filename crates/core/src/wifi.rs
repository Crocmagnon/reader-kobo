use std::time::{Duration, Instant};
use serde::{Serialize, Deserialize};

/// Where the user wants the Wi-Fi radio: always on, switched on when something needs it, or never.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WifiMode {
    Always,
    #[default]
    OnDemand,
    Off,
}


/// The radio's actual state, as read on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Radio {
    Off,
    On,
    /// Signal level in `0..=3`, `None` when unknown.
    Connected(Option<u8>),
}

/// Who needs the network: a user gesture, or something the reader does by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Explicit,
    Automatic,
}

/// What the caller must do to the radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    SwitchOn,
    SwitchOff,
    Scan,
}

/// An automatic use that may not switch the radio on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Denied;

/// Decides when the radio goes on and off. Pure: the caller reads the clock and the machine,
/// and carries out the returned actions.
#[derive(Debug)]
pub struct WifiManager {
    mode: WifiMode,
    idle_off: Duration,
    radio: Radio,
    uses: usize,
    last_use: Instant,
}

impl WifiManager {
    /// A radio already on is adopted as switched on on demand.
    pub fn new(mode: WifiMode, idle_off: Duration, radio: Radio, now: Instant) -> (Self, Option<Action>) {
        let mut manager = WifiManager { mode, idle_off, radio, uses: 0, last_use: now };
        let action = manager.switch_on_if_always();
        (manager, action)
    }

    pub fn mode(&self) -> WifiMode {
        self.mode
    }

    pub fn radio(&self) -> Radio {
        self.radio
    }

    pub fn may_switch_on(&self, use_: Use) -> bool {
        use_ == Use::Explicit || self.mode != WifiMode::Off
    }

    /// Starts a use of the network, to be ended by `release`.
    pub fn request(&mut self, use_: Use, now: Instant) -> Result<Option<Action>, Denied> {
        let action = match self.radio {
            Radio::Connected(_) => None,
            Radio::On if use_ == Use::Explicit => Some(Action::Scan),
            Radio::On => None,
            Radio::Off if self.may_switch_on(use_) => {
                self.radio = Radio::On;
                Some(Action::SwitchOn)
            },
            Radio::Off => return Err(Denied),
        };
        self.uses += 1;
        self.last_use = now;
        Ok(action)
    }

    pub fn release(&mut self, now: Instant) {
        self.uses = self.uses.saturating_sub(1);
        self.last_use = now;
    }

    /// Records the state read on the machine. Returns true when the radio just got connected.
    pub fn observe(&mut self, radio: Radio, now: Instant) -> bool {
        let previous = self.radio;
        self.radio = radio;
        if previous == Radio::Off && radio != Radio::Off {
            self.last_use = now;
        }
        matches!(radio, Radio::Connected(_)) && !matches!(previous, Radio::Connected(_))
    }

    pub fn tick(&mut self, now: Instant) -> Option<Action> {
        if self.mode == WifiMode::Always || self.radio == Radio::Off || self.uses > 0 ||
           now.duration_since(self.last_use) < self.idle_off {
            return None;
        }
        self.radio = Radio::Off;
        Some(Action::SwitchOff)
    }

    /// Leaving `Always`, the radio follows the idle rule from `now`.
    pub fn set_mode(&mut self, mode: WifiMode, now: Instant) -> Option<Action> {
        self.mode = mode;
        self.last_use = now;
        self.switch_on_if_always()
    }

    pub fn suspend(&mut self) -> Option<Action> {
        self.uses = 0;
        if self.radio == Radio::Off {
            return None;
        }
        self.radio = Radio::Off;
        Some(Action::SwitchOff)
    }

    pub fn resume(&mut self, now: Instant) -> Option<Action> {
        self.last_use = now;
        self.switch_on_if_always()
    }

    fn switch_on_if_always(&mut self) -> Option<Action> {
        if self.mode != WifiMode::Always || self.radio != Radio::Off {
            return None;
        }
        self.radio = Radio::On;
        Some(Action::SwitchOn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDLE: Duration = Duration::from_secs(180);

    fn manager(mode: WifiMode, radio: Radio, t0: Instant) -> WifiManager {
        WifiManager::new(mode, IDLE, radio, t0).0
    }

    #[test]
    fn explicit_always_allowed() {
        let t0 = Instant::now();
        for mode in [WifiMode::Always, WifiMode::OnDemand, WifiMode::Off] {
            let mut m = manager(mode, Radio::Off, t0);
            m.suspend();
            assert!(m.may_switch_on(Use::Explicit));
            assert_eq!(m.request(Use::Explicit, t0), Ok(Some(Action::SwitchOn)));
        }
    }

    #[test]
    fn automatic_denied_when_off() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::Off, Radio::Off, t0);
        assert!(!m.may_switch_on(Use::Automatic));
        assert_eq!(m.request(Use::Automatic, t0), Err(Denied));
    }

    #[test]
    fn automatic_allowed_on_demand() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::OnDemand, Radio::Off, t0);
        assert!(m.may_switch_on(Use::Automatic));
        assert_eq!(m.request(Use::Automatic, t0), Ok(Some(Action::SwitchOn)));
    }

    #[test]
    fn connected_radio_is_used_in_any_mode() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::Off, Radio::Connected(Some(2)), t0);
        assert_eq!(m.request(Use::Automatic, t0), Ok(None));
    }

    #[test]
    fn explicit_on_unconnected_radio_scans() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::OnDemand, Radio::On, t0);
        assert_eq!(m.request(Use::Explicit, t0), Ok(Some(Action::Scan)));
    }

    #[test]
    fn idle_off_after_delay() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::OnDemand, Radio::Off, t0);
        assert_eq!(m.request(Use::Automatic, t0), Ok(Some(Action::SwitchOn)));
        m.observe(Radio::Connected(None), t0);
        m.release(t0);
        assert_eq!(m.tick(t0 + Duration::from_secs(179)), None);
        assert_eq!(m.tick(t0 + IDLE), Some(Action::SwitchOff));
    }

    #[test]
    fn use_in_flight_blocks_idle_off() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::OnDemand, Radio::Off, t0);
        m.request(Use::Explicit, t0).unwrap();
        m.observe(Radio::Connected(None), t0);
        assert_eq!(m.tick(t0 + Duration::from_secs(3600)), None);
    }

    #[test]
    fn always_never_idles() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::Always, Radio::Connected(Some(3)), t0);
        m.request(Use::Automatic, t0).unwrap();
        m.release(t0);
        assert_eq!(m.tick(t0 + Duration::from_secs(3600)), None);
    }

    #[test]
    fn always_switches_on_at_start() {
        let t0 = Instant::now();
        let (_, action) = WifiManager::new(WifiMode::Always, IDLE, Radio::Off, t0);
        assert_eq!(action, Some(Action::SwitchOn));
        let (_, action) = WifiManager::new(WifiMode::Always, IDLE, Radio::On, t0);
        assert_eq!(action, None);
    }

    #[test]
    fn adopts_live_radio() {
        let t0 = Instant::now();
        let (mut m, action) = WifiManager::new(WifiMode::Off, IDLE, Radio::Connected(None), t0);
        assert_eq!(action, None);
        assert_eq!(m.radio(), Radio::Connected(None));
        assert_eq!(m.tick(t0 + IDLE), Some(Action::SwitchOff));
    }

    #[test]
    fn suspend_resume() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::OnDemand, Radio::Connected(None), t0);
        assert_eq!(m.suspend(), Some(Action::SwitchOff));
        assert_eq!(m.resume(t0), None);
        let mut m = manager(WifiMode::Always, Radio::Connected(None), t0);
        assert_eq!(m.suspend(), Some(Action::SwitchOff));
        assert_eq!(m.resume(t0), Some(Action::SwitchOn));
    }

    #[test]
    fn suspend_forgets_uses() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::OnDemand, Radio::Off, t0);
        m.request(Use::Automatic, t0).unwrap();
        m.suspend();
        m.request(Use::Explicit, t0).unwrap();
        m.observe(Radio::Connected(None), t0);
        m.release(t0);
        assert_eq!(m.tick(t0 + IDLE), Some(Action::SwitchOff));
    }

    #[test]
    fn observe_reports_new_connection() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::OnDemand, Radio::On, t0);
        assert!(m.observe(Radio::Connected(Some(1)), t0));
        assert!(!m.observe(Radio::Connected(Some(2)), t0));
        assert_eq!(m.radio(), Radio::Connected(Some(2)));
    }

    #[test]
    fn mode_change_to_always_switches_on() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::Off, Radio::Off, t0);
        assert_eq!(m.set_mode(WifiMode::Always, t0), Some(Action::SwitchOn));
        assert_eq!(m.mode(), WifiMode::Always);
    }

    #[test]
    fn leaving_always_starts_idle_rule() {
        let t0 = Instant::now();
        let mut m = manager(WifiMode::Always, Radio::Connected(None), t0);
        let t1 = t0 + Duration::from_secs(3600);
        assert_eq!(m.set_mode(WifiMode::OnDemand, t1), None);
        assert_eq!(m.tick(t1 + Duration::from_secs(179)), None);
        assert_eq!(m.tick(t1 + IDLE), Some(Action::SwitchOff));
    }
}
