use crate::input::TouchProto;
use lazy_static::lazy_static;
use std::env;
use std::fmt;

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Model {
    LibraColour,
    Sage,
    LibraH2O,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match *self {
            Model::LibraColour => write!(f, "Libra Colour"),
            Model::Sage => write!(f, "Sage"),
            Model::LibraH2O => write!(f, "Libra H₂O"),
        }
    }
}

#[derive(Debug)]
pub struct Device {
    pub model: Model,
    pub proto: TouchProto,
    pub dims: (u32, u32),
    pub dpi: u16,
}

impl Device {
    /// From the code name of the Kobo, its `PRODUCT` variable.
    pub fn new(product: &str) -> Device {
        match product {
            "storm" => Device {
                model: Model::LibraH2O,
                proto: TouchProto::MultiB,
                dims: (1264, 1680),
                dpi: 300,
            },
            "cadmus" => Device {
                model: Model::Sage,
                proto: TouchProto::MultiC,
                dims: (1440, 1920),
                dpi: 300,
            },
            "monza" => Device {
                model: Model::LibraColour,
                proto: TouchProto::MultiB,
                dims: (1264, 1680),
                dpi: 300,
            },
            _ => panic!(
                "unsupported Kobo (PRODUCT={product:?}): reader-kobo only runs on the \
                 Libra H₂O, the Libra Colour and the Sage"
            ),
        }
    }

    pub fn color_samples(&self) -> usize {
        match self.model {
            Model::LibraColour => 3,
            _ => 1,
        }
    }

    /// Whether the device may suspend now. MediaTek kernels hang when they suspend while
    /// charging (KOReader #12221), so these wait for the cable to go.
    pub fn may_suspend(&self, charging: bool) -> bool {
        !charging || self.model != Model::LibraColour
    }

    pub fn has_power_cover(&self) -> bool {
        matches!(self.model, Model::Sage)
    }

    pub fn should_invert_buttons(&self, rotation: i8) -> bool {
        let sr = self.startup_rotation();
        let (_, dir) = self.mirroring_scheme();

        rotation == (4 + sr - dir) % 4 || rotation == (4 + sr - 2 * dir) % 4
    }

    pub fn orientation(&self, rotation: i8) -> Orientation {
        if self.should_swap_axes(rotation) {
            Orientation::Portrait
        } else {
            Orientation::Landscape
        }
    }

    pub fn mark(&self) -> u8 {
        match self.model {
            Model::LibraColour => 13,
            Model::Sage => 8,
            Model::LibraH2O => 7,
        }
    }

    pub fn should_mirror_axes(&self, rotation: i8) -> (bool, bool) {
        let (mxy, dir) = self.mirroring_scheme();
        let mx = (4 + (mxy + dir)) % 4;
        let my = (4 + (mxy - dir)) % 4;
        let mirror_x = mxy == rotation || mx == rotation;
        let mirror_y = mxy == rotation || my == rotation;
        (mirror_x, mirror_y)
    }

    // Returns the center and direction of the mirroring pattern.
    pub fn mirroring_scheme(&self) -> (i8, i8) {
        match self.model {
            Model::LibraH2O => (3, 1),
            Model::Sage => (0, 1),
            Model::LibraColour => (2, 1),
        }
    }

    pub fn should_swap_axes(&self, rotation: i8) -> bool {
        rotation % 2 == self.swapping_scheme()
    }

    pub fn swapping_scheme(&self) -> i8 {
        match self.model {
            Model::LibraH2O => 0,
            _ => 1,
        }
    }

    // The written rotation that makes the screen be in portrait mode
    // with the Kobo logo at the bottom.
    pub fn startup_rotation(&self) -> i8 {
        match self.model {
            Model::LibraH2O => 0,
            Model::Sage | Model::LibraColour => 1,
        }
    }

    // Return a device independent rotation value given
    // the device dependent written rotation value *n*.
    pub fn to_canonical(&self, n: i8) -> i8 {
        let (_, dir) = self.mirroring_scheme();
        (4 + dir * (n - self.startup_rotation())) % 4
    }

    // Return a device dependent written rotation value given
    // the device independent rotation value *n*.
    pub fn from_canonical(&self, n: i8) -> i8 {
        let (_, dir) = self.mirroring_scheme();
        (self.startup_rotation() + (4 + dir * n) % 4) % 4
    }

    pub fn transformed_gyroscope_rotation(&self, n: i8) -> i8 {
        match self.model {
            Model::LibraH2O => n ^ 1,
            Model::Sage | Model::LibraColour => (6 - n) % 4,
        }
    }
}

lazy_static! {
    pub static ref CURRENT_DEVICE: Device = {
        // The Kobo binary refuses to start without `PRODUCT`: the default serves the tests
        // and the emulator.
        let product = env::var("PRODUCT").unwrap_or_else(|_| "storm".to_string());

        Device::new(&product)
    };
}

#[cfg(test)]
mod tests {
    use super::{Device, Orientation};
    use crate::input::TouchProto;

    /// Every value derived from the model, for the three supported Kobos.
    #[test]
    fn supported_devices_keep_their_values() {
        // (device, name, touch protocol, dims, mark, colour samples, power cover,
        //  suspends while charging, mirroring scheme, swapping scheme, startup rotation)
        #[rustfmt::skip]
        let expected = [
            (Device::new("storm"), "Libra H₂O", TouchProto::MultiB, (1264, 1680), 7, 1, false, true, (3, 1), 0, 0),
            (Device::new("cadmus"), "Sage", TouchProto::MultiC, (1440, 1920), 8, 1, true, true, (0, 1), 1, 1),
            (Device::new("monza"), "Libra Colour", TouchProto::MultiB, (1264, 1680), 13, 3, false, false, (2, 1), 1, 1),
        ];
        for (d, name, proto, dims, mark, samples, cover, suspends, mirroring, swapping, startup) in
            expected
        {
            assert_eq!(d.model.to_string(), name);
            assert_eq!((d.proto, d.dims, d.dpi), (proto, dims, 300), "{name}");
            assert_eq!((d.mark(), d.color_samples()), (mark, samples), "{name}");
            assert_eq!(d.has_power_cover(), cover, "{name}");
            assert!(d.may_suspend(false), "{name}");
            assert_eq!(d.may_suspend(true), suspends, "{name}");
            assert_eq!(d.mirroring_scheme(), mirroring, "{name}");
            assert_eq!(d.swapping_scheme(), swapping, "{name}");
            assert_eq!(d.startup_rotation(), startup, "{name}");
        }
    }

    /// The same, for what depends on a rotation: each array is indexed by it, 0 to 3.
    #[test]
    fn supported_devices_keep_their_rotations() {
        use Orientation::{Landscape as L, Portrait as P};
        const F: bool = false;
        const T: bool = true;
        // (device, mirrored axes, inverted buttons, orientation, canonical, gyroscope)
        #[rustfmt::skip]
        let expected = [
            (Device::new("storm"), [(T, F), (F, F), (F, T), (T, T)], [F, F, T, T], [P, L, P, L], [0, 1, 2, 3], [1, 0, 3, 2]),
            (Device::new("cadmus"), [(T, T), (T, F), (F, F), (F, T)], [T, F, F, T], [L, P, L, P], [3, 0, 1, 2], [2, 1, 0, 3]),
            (Device::new("monza"), [(F, F), (F, T), (T, T), (T, F)], [T, F, F, T], [L, P, L, P], [3, 0, 1, 2], [2, 1, 0, 3]),
        ];
        for (d, mirrored, inverted, orientation, canonical, gyroscope) in expected {
            for n in 0..4 {
                let (i, at) = (n as usize, format!("{} at {n}", d.model));
                assert_eq!(d.should_mirror_axes(n), mirrored[i], "{at}");
                assert_eq!(d.should_invert_buttons(n), inverted[i], "{at}");
                assert_eq!(d.orientation(n), orientation[i], "{at}");
                assert_eq!(d.to_canonical(n), canonical[i], "{at}");
                assert_eq!(d.from_canonical(canonical[i]), n, "{at}");
                assert_eq!(d.transformed_gyroscope_rotation(n), gyroscope[i], "{at}");
            }
        }
    }

    #[test]
    #[should_panic(expected = "unsupported Kobo (PRODUCT=\"frost\")")]
    fn another_kobo_is_refused() {
        Device::new("frost");
    }
}
