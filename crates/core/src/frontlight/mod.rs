mod standard;
mod natural;
mod premixed;

use serde::{Serialize, Deserialize};
pub use self::standard::StandardFrontlight;
pub use self::natural::NaturalFrontlight;
pub use self::premixed::PremixedFrontlight;

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct LightLevels {
    pub intensity: f32,
    pub warmth: f32,
}

impl Default for LightLevels {
    fn default() -> Self {
        LightLevels {
            intensity: 50.0,
            warmth: 0.0,
        }
    }
}

pub trait Frontlight {
    // value is a percentage.
    fn set_intensity(&mut self, value: f32);
    fn set_warmth(&mut self, value: f32);
    fn levels(&self) -> LightLevels;

    fn restore(&mut self) {
        let levels = self.levels();
        self.set_intensity(levels.intensity);
    }
}

impl Frontlight for LightLevels {
    fn set_intensity(&mut self, value: f32) {
        self.intensity = value;
    }

    fn set_warmth(&mut self, value: f32) {
        self.warmth = value;
    }

    fn levels(&self) -> LightLevels {
        *self
    }
}
