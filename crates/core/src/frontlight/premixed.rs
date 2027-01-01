use super::{Frontlight, LightLevels};
use crate::device::CURRENT_DEVICE;
use anyhow::Error;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

const FRONTLIGHT_WHITE: &str = "/sys/class/backlight/mxc_msp430.0/brightness";

// Libra H₂O, Libra Colour
const FRONTLIGHT_ORANGE_B: &str = "/sys/class/backlight/lm3630a_led/color";
// Sage
const FRONTLIGHT_ORANGE_C: &str = "/sys/class/leds/aw99703-bl_FL1/color";

pub struct PremixedFrontlight {
    intensity: f32,
    warmth: f32,
    white: File,
    orange: File,
}

impl PremixedFrontlight {
    pub fn new(intensity: f32, warmth: f32) -> Result<PremixedFrontlight, Error> {
        let white = OpenOptions::new().write(true).open(FRONTLIGHT_WHITE)?;
        let orange_path = if Path::new(FRONTLIGHT_ORANGE_C).exists() {
            FRONTLIGHT_ORANGE_C
        } else {
            FRONTLIGHT_ORANGE_B
        };
        let orange = OpenOptions::new().write(true).open(orange_path)?;
        Ok(PremixedFrontlight {
            intensity,
            warmth,
            white,
            orange,
        })
    }
}

impl Frontlight for PremixedFrontlight {
    fn set_intensity(&mut self, intensity: f32) {
        let white = intensity.round() as i16;
        if let Err(e) = write!(self.white, "{}", white) {
            eprintln!("Can't set the frontlight intensity: {e:#}.");
        }
        self.intensity = intensity;
    }

    fn set_warmth(&mut self, warmth: f32) {
        let mut orange = (warmth / 10.0).round() as i16;
        if CURRENT_DEVICE.mark() != 8 {
            orange = 10 - orange;
        }
        if let Err(e) = write!(self.orange, "{}", orange) {
            eprintln!("Can't set the frontlight warmth: {e:#}.");
        }
        self.warmth = warmth;
    }

    fn levels(&self) -> LightLevels {
        LightLevels {
            intensity: self.intensity,
            warmth: self.warmth,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_the_system_refuses_is_not_fatal() {
        // Writing to it fails with ENOSPC.
        let full = || OpenOptions::new().write(true).open("/dev/full").unwrap();
        let mut frontlight = PremixedFrontlight {
            intensity: 0.0,
            warmth: 0.0,
            white: full(),
            orange: full(),
        };
        frontlight.set_intensity(50.0);
        frontlight.set_warmth(50.0);
    }
}
