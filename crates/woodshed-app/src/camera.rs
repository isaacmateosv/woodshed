//! The player's eye: a pinhole camera looking at a neck of true dimensions, from where a seated
//! player's eyes are. Lengths are millimetres. The board lies in the plane z = 0: x runs along
//! the strings from the nut to the bridge, y across them from the bass side to the treble side
//! (0 = the middle of the board), z out of the board toward the player.

use eframe::egui::{Pos2, Rect, pos2};

pub type V3 = [f64; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, k: f64) -> V3 {
    a.map(|v| v * k)
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> V3 {
    mul(a, 1.0 / len(a).max(1e-9))
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A neck's measurements.
#[derive(Clone, Copy, Debug)]
pub struct Neck {
    /// nut to bridge
    pub scale: f64,
    /// width of the board at the nut, and what it would be at the bridge
    pub nut: f64,
    pub bridge: f64,
}

impl Neck {
    /// Common dimensions: a 25.5-inch guitar, a seven-string, a 34-inch bass.
    pub fn of(strings: usize, bass: bool) -> Neck {
        match (bass, strings) {
            (true, n) => {
                let extra = n.saturating_sub(4) as f64;
                Neck { scale: 864.0, nut: 40.0 + 7.0 * extra, bridge: 66.0 + 18.0 * extra }
            }
            (false, n) if n > 6 => Neck { scale: 648.0, nut: 48.0, bridge: 70.0 },
            _ => Neck { scale: 648.0, nut: 42.5, bridge: 60.0 },
        }
    }
    /// The board's width at `x` (mm from the nut).
    pub fn width(&self, x: f64) -> f64 {
        self.nut + (self.bridge - self.nut) * x / self.scale
    }
}

/// Where the eyes are: over the end of the neck, about half a metre from it, on the bass side
/// and out in front, as when leaning over to watch the fretting hand.
pub fn player_eye(neck: &Neck) -> V3 {
    [0.62 * neck.scale, -290.0, 370.0]
}

/// The camera, framed on a stretch of the neck. Framing only zooms and crops, which leaves the
/// perspective exactly as the eye has it.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    eye: V3,
    right: V3,
    down: V3,
    fwd: V3,
    zoom: f64,
    at: [f64; 2],
    mirror: Option<f32>,
}

impl Camera {
    /// Looks at the board between `x0` and `x1` and fits it into `r`.
    pub fn new(neck: &Neck, x0: f64, x1: f64, r: Rect, lefty: bool) -> Camera {
        let eye = player_eye(neck);
        let fwd = unit(sub([(x0 + x1) / 2.0, 0.0, 0.0], eye));
        // the head tilts so that the neck runs level
        let along = [1.0, 0.0, 0.0];
        let right = unit(sub(along, mul(fwd, dot(along, fwd))));
        // the board's treble side is the far side: up in the picture
        let down = {
            let d = cross(fwd, right);
            if d[1] > 0.0 { mul(d, -1.0) } else { d }
        };
        let mut cam = Camera { eye, right, down, fwd, zoom: 1.0, at: [0.0, 0.0], mirror: None };
        let corners = [(x0, -0.5), (x1, -0.5), (x1, 0.5), (x0, 0.5)].map(|(x, v)| cam.place([x, v * neck.width(x), 0.0]).0);
        let b = Rect::from_points(&corners.map(|c| pos2(c.x * 1000.0, c.y * 1000.0)));
        cam.zoom = 1000.0 * (r.width() / b.width()).min(r.height() / b.height()) as f64;
        let k = cam.zoom / 1000.0;
        cam.at = [r.center().x as f64 - b.center().x as f64 * k, r.center().y as f64 - b.center().y as f64 * k];
        cam.mirror = lefty.then_some(r.left() + r.right());
        cam
    }

    /// Where a point appears, and how many pixels a millimetre takes there.
    pub fn place(&self, p: V3) -> (Pos2, f64) {
        let d = sub(p, self.eye);
        let k = self.zoom / dot(d, self.fwd).max(1.0);
        let x = (self.at[0] + dot(d, self.right) * k) as f32;
        let y = (self.at[1] + dot(d, self.down) * k) as f32;
        (pos2(self.mirror.map_or(x, |m| m - x), y), k)
    }

    /// How far a point is from the eye, along the line of sight.
    pub fn depth(&self, p: V3) -> f64 {
        dot(sub(p, self.eye), self.fwd)
    }

    /// What is seen at a point of the picture: where the look meets the board's plane, how it goes
    /// on from there for every millimetre of depth, and how deep that is.
    pub fn look(&self, p: Pos2) -> (V3, V3, f64) {
        let x = self.mirror.map_or(p.x, |m| m - p.x) as f64;
        let (u, v) = ((x - self.at[0]) / self.zoom, (p.y as f64 - self.at[1]) / self.zoom);
        let dir = add(self.fwd, add(mul(self.right, u), mul(self.down, v)));
        let depth = -self.eye[2] / dir[2];
        (add(self.eye, mul(dir, depth)), dir, depth)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    fn rect() -> Rect {
        Rect::from_min_size(pos2(20.0, 30.0), vec2(900.0, 220.0))
    }

    #[test]
    fn the_stretch_of_neck_fills_its_frame() {
        let n = Neck::of(6, false);
        for (x0, x1) in [(0.0, 200.0), (130.0, 324.0), (324.0, 430.0)] {
            let c = Camera::new(&n, x0, x1, rect(), false);
            let pts: Vec<Pos2> =
                [(x0, -0.5), (x1, -0.5), (x1, 0.5), (x0, 0.5)].iter().map(|&(x, v)| c.place([x, v * n.width(x), 0.0]).0).collect();
            let b = Rect::from_points(&pts);
            assert!(rect().expand(0.5).contains_rect(b), "{b:?}");
            assert!((b.width() - 900.0).abs() < 1.0 || (b.height() - 220.0).abs() < 1.0, "{b:?}");
        }
    }

    #[test]
    fn it_is_the_players_view() {
        let n = Neck::of(6, false);
        let c = Camera::new(&n, 0.0, 200.0, rect(), false);
        let (bass, near) = c.place([100.0, -20.0, 0.0]);
        let (treble, far) = c.place([100.0, 20.0, 0.0]);
        assert!(bass.y > treble.y && near > far, "the low string is the nearest");
        let (nut, kn) = c.place([0.0, 0.0, 0.0]);
        let (body, kb) = c.place([200.0, 0.0, 0.0]);
        assert!(nut.x < body.x && kb > kn, "the nut is to the left and further away");
        assert!((nut.y - body.y).abs() < 0.01, "the neck runs level");
        // straight above the board is up, and nearer
        let (up, ku) = c.place([100.0, -20.0, 30.0]);
        assert!(up.y < bass.y && ku > near);
        // the eye is at a distance a head can be at
        assert!((380.0..600.0).contains(&c.depth([100.0, 0.0, 0.0])));
    }

    #[test]
    fn a_look_meets_the_board_where_the_board_appears() {
        let n = Neck::of(6, false);
        for lefty in [false, true] {
            let c = Camera::new(&n, 100.0, 300.0, rect(), lefty);
            for q in [[120.0, -20.0, 0.0], [200.0, 0.0, 0.0], [290.0, 21.0, 0.0]] {
                let (hit, dir, depth) = c.look(c.place(q).0);
                assert!(len(sub(hit, q)) < 0.01, "{q:?} {hit:?}");
                assert!((depth - c.depth(q)).abs() < 0.01);
                // it goes on straight behind the point: down through the board, away from the eye
                assert!(dir[2] < 0.0 && dir[1] > 0.0);
                let on = add(hit, mul(dir, 30.0));
                assert!((c.place(on).0 - c.place(q).0).length() < 0.05 && (c.depth(on) - depth - 30.0).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn up_the_neck_it_looks_different_from_down_by_the_nut() {
        let n = Neck::of(6, false);
        // how much a fret leans, by the nut (far off to the left) and under the eyes
        let lean = |x: f64| {
            let c = Camera::new(&n, x - 80.0, x + 80.0, rect(), false);
            let (a, b) = (c.place([x, -20.0, 0.0]).0, c.place([x, 20.0, 0.0]).0);
            ((b.x - a.x) / (a.y - b.y)).abs()
        };
        assert!(lean(80.0) > lean(400.0) + 0.1, "{} {}", lean(80.0), lean(400.0));
    }

    #[test]
    fn left_handed_is_the_mirror_image() {
        let n = Neck::of(4, true);
        let (a, b) = (Camera::new(&n, 0.0, 300.0, rect(), false), Camera::new(&n, 0.0, 300.0, rect(), true));
        let p = [70.0, 11.0, 5.0];
        let (pa, pb) = (a.place(p).0, b.place(p).0);
        assert!((pa.x + pb.x - rect().left() - rect().right()).abs() < 0.01 && pa.y == pb.y);
    }
}
