use crate::device::Device;
use crate::framebuffer::Pixmap;
use crate::geom::Dir;

/// Maps a vector of the screen as laid out at one display rotation to the same physical
/// vector on the screen as laid out at another, from the axis swaps and mirrors the
/// touch panel uses at each rotation.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Turn([[i32; 2]; 2]);

impl Turn {
    pub fn between(device: &Device, to: i8, from: i8) -> Turn {
        let screen = |r: i8| {
            let (mx, my) = device.should_mirror_axes(r);
            let (sx, sy) = (if mx { -1 } else { 1 }, if my { -1 } else { 1 });
            if device.should_swap_axes(r) {
                [[0, sx], [sy, 0]]
            } else {
                [[sx, 0], [0, sy]]
            }
        };
        // from ← panel ← to; a signed permutation's inverse is its transpose.
        let (a, b) = (screen(from), screen(to));
        let b_inv = [[b[0][0], b[1][0]], [b[0][1], b[1][1]]];
        let mut m = [[0; 2]; 2];
        for i in 0..2 {
            for j in 0..2 {
                m[i][j] = a[i][0] * b_inv[0][j] + a[i][1] * b_inv[1][j];
            }
        }
        Turn(m)
    }

    pub fn swaps(&self) -> bool {
        self.0[0][0] == 0
    }

    /// The screen edge on which what is turned has its bottom.
    pub fn bottom(&self) -> Dir {
        match (self.0[0][1], self.0[1][1]) {
            (_, 1) => Dir::South,
            (_, -1) => Dir::North,
            (1, _) => Dir::East,
            _ => Dir::West,
        }
    }
}

/// `pixmap`, laid out for a screen at one rotation, as it must be drawn on a screen at
/// another for it to look the same to someone holding the device at the first.
pub fn turned(pixmap: &Pixmap, turn: Turn) -> Pixmap {
    let Turn(m) = turn;
    let (w, h) = (pixmap.width as i32, pixmap.height as i32);
    let (tw, th) = if turn.swaps() { (h, w) } else { (w, h) };
    let mut result = Pixmap::new(tw as u32, th as u32, pixmap.samples);
    let offset = |coeffs: [i32; 2], extent: i32| {
        if coeffs[0] + coeffs[1] < 0 {
            extent - 1
        } else {
            0
        }
    };
    let (ox, oy) = (offset(m[0], tw), offset(m[1], th));
    let s = pixmap.samples;
    for y in 0..h {
        for x in 0..w {
            let tx = (m[0][0] * x + m[0][1] * y + ox) as usize;
            let ty = (m[1][0] * x + m[1][1] * y + oy) as usize;
            let src = s * (y * w + x) as usize;
            let dst = s * (ty * tw as usize + tx);
            result.data[dst..dst + s].copy_from_slice(&pixmap.data[src..src + s]);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: Turn = Turn([[1, 0], [0, 1]]);

    #[test]
    fn turns_between_rotations_are_rotations_never_mirrors() {
        // Libra Colour, Libra H₂O, and a model mirroring the other way.
        for product in ["monza", "storm", "frost"] {
            let device = Device::new(product, "");
            for from in 0..4 {
                assert_eq!(
                    Turn::between(&device, from, from),
                    IDENTITY,
                    "{} {}",
                    product,
                    from
                );
                for to in 0..4 {
                    let Turn(m) = Turn::between(&device, to, from);
                    assert_eq!(
                        m[0][0] * m[1][1] - m[0][1] * m[1][0],
                        1,
                        "{} {} → {}",
                        product,
                        from,
                        to
                    );
                    assert_eq!(
                        Turn::between(&device, to, from).swaps(),
                        (to - from) % 2 != 0,
                        "{} {} → {}",
                        product,
                        from,
                        to
                    );
                    let Turn(back) = Turn::between(&device, from, to);
                    assert_eq!(
                        back,
                        [[m[0][0], m[1][0]], [m[0][1], m[1][1]]],
                        "{} {} → {}",
                        product,
                        from,
                        to
                    );
                }
            }
        }
    }

    #[test]
    fn turning_a_pixmap_moves_its_pixels() {
        // 2×1 grey pixmap: [10, 20].
        let pixmap = Pixmap {
            width: 2,
            height: 1,
            samples: 1,
            data: vec![10, 20],
        };
        let quarter = Turn([[0, -1], [1, 0]]);
        let p = turned(&pixmap, quarter);
        assert_eq!((p.width, p.height), (1, 2));
        // (x, y) → (-y, x): (0, 0) stays at the top, (1, 0) goes below it.
        assert_eq!(p.data, vec![10, 20]);
        let p = turned(&pixmap, Turn([[0, 1], [-1, 0]]));
        assert_eq!(p.data, vec![20, 10]);
        let p = turned(&pixmap, Turn([[-1, 0], [0, -1]]));
        assert_eq!((p.width, p.height, p.data), (2, 1, vec![20, 10]));
        assert_eq!(turned(&pixmap, IDENTITY).data, vec![10, 20]);
    }
}
