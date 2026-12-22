//! The hand as a body: a jointed skeleton with a real hand's proportions, and a small painter
//! that turns it into one soft, see-through picture.
//!
//! The skeleton works in millimetres in the neck's space (see [`crate::camera`]). Each finger
//! has its three bones and bends the way fingers do: from the tip on the string back to the
//! knuckle, arching away from the board, the last joint following the middle one.

use crate::camera::{V3, add, len, mul, sub, unit};
use eframe::egui::{Color32, ColorImage, Pos2, Rect, pos2, vec2};

/// Bone lengths, knuckle to tip: index, middle, ring, little finger (an adult hand).
const BONES: [[f64; 3]; 4] = [[43.0, 25.0, 21.0], [47.0, 29.0, 22.0], [44.0, 28.0, 22.0], [35.0, 21.0, 19.0]];
/// Finger thickness (radius) at the knuckle, middle joint, last joint and tip.
const THICK: [f64; 4] = [9.6, 8.6, 7.6, 6.6];
const FINGER_SIZE: [f64; 4] = [1.0, 1.03, 0.98, 0.86];

/// What a finger is asked to do.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    /// where the fingertip goes on the board
    pub x: f64,
    pub y: f64,
    /// 0 = lifted, 1 = pressing
    pub press: f64,
    /// laid flat across the strings
    pub barre: bool,
}

/// A stretch of flesh between two points.
#[derive(Clone, Copy, Debug)]
pub struct Bone {
    pub a: V3,
    pub b: V3,
    pub ra: f64,
    pub rb: f64,
}

#[derive(Clone, Debug)]
pub struct Body {
    /// knuckle, middle joint, last joint, tip of each finger
    pub fingers: [[V3; 4]; 4],
    /// the back of the hand, from the knuckles to the wrist
    pub palm: Vec<Bone>,
    pub thumb: Vec<Bone>,
}

fn mix(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

/// The bent finger from `root` to `tip`, bones `l`, arching toward +z.
fn bend(root: V3, tip: V3, l: [f64; 3]) -> [V3; 4] {
    let d = sub(tip, root);
    let want = len(d);
    let total: f64 = l.iter().sum();
    // a finger that cannot reach straightens and, for the sake of the picture, grows a little
    let l = if want > 0.995 * total { l.map(|v| v * want / (0.995 * total)) } else { l };
    // the chain in its own plane, the first bone along the axis, the joints turning by `c` and
    // two thirds of `c`, as tendons make them
    let chain = |c: f64| {
        let (a1, a2) = (c, c * 5.0 / 3.0);
        let p1 = (l[0], 0.0);
        let p2 = (p1.0 + l[1] * a1.cos(), p1.1 - l[1] * a1.sin());
        (p1, p2, (p2.0 + l[2] * a2.cos(), p2.1 - l[2] * a2.sin()))
    };
    let (mut lo, mut hi) = (0.0, 1.9);
    for _ in 0..30 {
        let c = (lo + hi) / 2.0;
        let e = chain(c).2;
        if e.0.hypot(e.1) > want { lo = c } else { hi = c }
    }
    let (p1, p2, e) = chain(lo);
    let turn = e.1.atan2(e.0);
    // the plane of the finger: along root -> tip, and as much "up" as is square to that
    let ux = unit(d);
    let up = unit(sub([0.0, 0.0, 1.0], mul(ux, ux[2])));
    let place = |p: (f64, f64)| {
        let (s, c) = (-turn).sin_cos();
        let (x, y) = (p.0 * c - p.1 * s, p.0 * s + p.1 * c);
        add(root, add(mul(ux, x), mul(up, y)))
    };
    [root, place(p1), place(p2), tip]
}

/// The hand that puts its fingers on `t`. `half` is half the board's width there, `size` how
/// long the fingers are against an adult hand's, `spread` the distance between knuckles, and
/// `body` where the player's body is along the neck: the forearm comes from there.
pub fn pose(t: &[Target; 4], half: f64, size: f64, spread: f64, body: f64) -> Body {
    let weight = |k: usize| 0.2 + t[k].press;
    let sum: f64 = (0..4).map(weight).sum();
    let off = |k: usize| (k as f64 - 1.5) * spread;
    // the hand sits where its working fingers need it
    let cx = (0..4).map(|k| weight(k) * (t[k].x - off(k))).sum::<f64>() / sum;
    // to reach the low strings the wrist pushes the knuckles forward, over the edge of the board;
    // for the high ones it drops back behind it
    let deep = ((0..4).map(|k| weight(k) * (half - t[k].y)).sum::<f64>() / sum / (2.0 * half)).clamp(0.0, 1.0);
    let out = half + size * mix(31.0, 7.0, deep);
    let rise = size * mix(-24.0, 13.0, deep);
    // the forearm comes from the body, so the knuckles run slightly away from the neck there
    let lean = ((body - cx) / 400.0).clamp(-0.4, 1.0);
    let fingers = std::array::from_fn(|k| {
        let arc = [2.0, 0.0, 1.5, 6.0][k] * size;
        let root = [cx + off(k), out + arc + lean * 2.0 * k as f64 * size, rise - 0.6 * arc];
        let r = THICK[3] * FINGER_SIZE[k] * size;
        let lifted = 1.0 - t[k].press;
        // a lifted finger relaxes toward its own knuckle and hovers
        let tip = [mix(t[k].x, root[0], 0.35 * lifted), t[k].y, 0.75 * r + 10.0 * size * lifted];
        let l = BONES[k].map(|v| v * size);
        if t[k].barre {
            // flat across the strings
            let at = |u: f64| [mix(root[0], tip[0], u), mix(root[1], tip[1], u), mix(root[2], tip[2], (u * 2.5).min(1.0))];
            [root, at(0.45), at(0.75), tip]
        } else {
            bend(root, tip, l)
        }
    });
    let wrist = [cx + lean * 38.0 * size, out + 78.0 * size, rise - 46.0 * size];
    let palm = (0..4)
        .map(|k| {
            let w = add(wrist, [(k as f64 - 1.5) * 9.0 * size, 0.0, 0.0]);
            Bone { a: fingers[k][0], b: w, ra: 11.5 * size, rb: 15.0 * size }
        })
        .collect();
    // the thumb, behind the neck, across from the middle finger: its tip shows past the edge
    let tx = cx - 0.35 * spread;
    let (knee, end) = ([tx + 6.0 * size, half * 0.2, -24.0 * size], [tx, -half - 5.0 * size, -9.0 * size]);
    let thumb = vec![Bone { a: knee, b: end, ra: 11.0 * size, rb: 9.0 * size }];
    Body { fingers, palm, thumb }
}

/// A piece of the hand on screen: a tapered capsule, `z` toward the viewer, all in points.
#[derive(Clone, Copy, Debug)]
pub struct Blob {
    pub a: Pos2,
    pub b: Pos2,
    pub za: f32,
    pub zb: f32,
    pub ra: f32,
    pub rb: f32,
}

/// The groups of blobs to paint: the parts of a group melt together, groups lie on each other.
pub fn blobs(body: &Body, size: f64, place: &dyn Fn(V3) -> (Pos2, f64, f64)) -> (Vec<Vec<Blob>>, Vec<Vec<Blob>>) {
    let blob = |b: &Bone| {
        let ((pa, ka, da), (pb, kb, db)) = (place(b.a), place(b.b));
        Blob { a: pa, b: pb, za: da as f32, zb: db as f32, ra: (b.ra * ka) as f32, rb: (b.rb * kb) as f32 }
    };
    let mut hand: Vec<Vec<Blob>> = vec![body.palm.iter().map(blob).collect()];
    for (k, j) in body.fingers.iter().enumerate() {
        let r = THICK.map(|v| v * FINGER_SIZE[k] * size);
        hand.push((0..3).map(|i| blob(&Bone { a: j[i], b: j[i + 1], ra: r[i], rb: r[i + 1] })).collect());
    }
    (hand, vec![body.thumb.iter().map(blob).collect()])
}

/// How solid the hand is: its flesh, and its outline.
const FLESH: f32 = 0.42;
const RIM: f32 = 0.85;
/// The hand dissolves over this many points at the top of its frame.
const SOFT_TOP: f32 = 44.0;
/// The picture never gets larger than this on a side (pixels). It is all soft shading, so it
/// scales up well on a dense screen, and painting it has to leave most of a frame's 16 ms free.
const MAX_SIDE: f32 = 420.0;

/// Paints the groups as one translucent picture: every pixel is covered once, whatever lies over
/// what, so the notes stay readable through the hand. `clip` bounds it; `fade` is the stretch
/// (screen y, solid then gone) over which the wrist dissolves. Returns the picture and its place.
pub fn paint(groups: &[Vec<Blob>], clip: Rect, ppp: f32, fade: Option<(Pos2, Pos2)>) -> Option<(ColorImage, Rect)> {
    let mut bound = Rect::NOTHING;
    for b in groups.iter().flatten() {
        bound = bound.union(Rect::from_center_size(b.a, vec2(2.0, 2.0) * (b.ra + 2.0)));
        bound = bound.union(Rect::from_center_size(b.b, vec2(2.0, 2.0) * (b.rb + 2.0)));
    }
    let r = bound.intersect(clip);
    if !r.is_finite() || r.width() < 1.0 || r.height() < 1.0 {
        return None;
    }
    let s = ppp.min(MAX_SIDE / r.width().max(r.height()));
    let (w, h) = ((r.width() * s).ceil() as usize, (r.height() * s).ceil() as usize);
    // per pixel: the height of the nearest surface and the way it faces
    let mut top = vec![(f32::NEG_INFINITY, [0.0f32; 3]); w * h];
    let mut melt = vec![(0.0f32, 0.0f32, [0.0f32; 3]); w * h];
    for g in groups {
        let soft = 0.22 * g.iter().map(|b| b.ra.max(b.rb)).fold(0.0, f32::max).max(0.5);
        let base = g.iter().map(|b| b.za.max(b.zb)).fold(f32::NEG_INFINITY, f32::max);
        // only the group's own corner of the picture is touched
        let (mut gx, mut gy) = ((w, 0), (h, 0));
        for b in g {
            let rr = b.ra.max(b.rb);
            let x0 = (((b.a.x.min(b.b.x) - rr - r.left()) * s).floor().max(0.0)) as usize;
            let x1 = (((b.a.x.max(b.b.x) + rr - r.left()) * s).ceil().max(0.0) as usize).min(w);
            let y0 = (((b.a.y.min(b.b.y) - rr - r.top()) * s).floor().max(0.0)) as usize;
            let y1 = (((b.a.y.max(b.b.y) + rr - r.top()) * s).ceil().max(0.0) as usize).min(h);
            gx = (gx.0.min(x0), gx.1.max(x1));
            gy = (gy.0.min(y0), gy.1.max(y1));
            let ab = b.b - b.a;
            let inv = 1.0 / ab.length_sq().max(1e-6);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = pos2(r.left() + (x as f32 + 0.5) / s, r.top() + (y as f32 + 0.5) / s);
                    let u = ((p - b.a).dot(ab) * inv).clamp(0.0, 1.0);
                    let d = p - (b.a + ab * u);
                    let rad = b.ra + (b.rb - b.ra) * u;
                    let q = rad * rad - d.length_sq();
                    if q <= 0.0 {
                        continue;
                    }
                    let q = q.sqrt();
                    let z = b.za + (b.zb - b.za) * u + q;
                    let k = ((z - base) / soft).clamp(-60.0, 60.0).exp();
                    let m = &mut melt[y * w + x];
                    m.0 += k;
                    m.1 += k * z;
                    for (a, n) in m.2.iter_mut().zip([d.x / rad, d.y / rad, q / rad]) {
                        *a += k * n;
                    }
                }
            }
        }
        for y in gy.0..gy.1 {
            for i in y * w + gx.0..y * w + gx.1.max(gx.0) {
                let m = std::mem::take(&mut melt[i]);
                if m.0 > 0.0 && m.1 / m.0 > top[i].0 {
                    top[i] = (m.1 / m.0, m.2.map(|v| v / m.0));
                }
            }
        }
    }
    let light = [-0.42f32, -0.6, 0.68];
    let mut px = Vec::with_capacity(w * h);
    for (i, (z, n)) in top.iter().enumerate() {
        if !z.is_finite() {
            px.push(Color32::TRANSPARENT);
            continue;
        }
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
        let n = n.map(|v| v / l);
        let lit = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
        // edges turn away from the eye: they darken and thicken into an outline
        let edge = ((0.62 - n[2]) / 0.4).clamp(0.0, 1.0);
        let shine = lit.powi(24) * 0.35;
        let tone = 0.62 + 0.42 * lit;
        let skin = [250.0f32, 214.0, 184.0];
        let ink = [70.0f32, 34.0, 22.0];
        let mut a = FLESH + (RIM - FLESH) * edge + 0.25 * shine;
        if let Some((from, to)) = fade {
            let p = pos2(r.left() + ((i % w) as f32 + 0.5) / s, r.top() + ((i / w) as f32 + 0.5) / s);
            let k = ((p - from).dot(to - from) / (to - from).length_sq().max(1e-6)).clamp(0.0, 1.0);
            a *= 1.0 - k * k * (3.0 - 2.0 * k);
        }
        // nothing is cut off at the frame's top: it dissolves
        let k = ((r.top() - clip.top() + ((i / w) as f32 + 0.5) / s) / SOFT_TOP).clamp(0.0, 1.0);
        a *= k * k * (3.0 - 2.0 * k);
        let c: [u8; 3] = std::array::from_fn(|j| {
            let body = (skin[j] * tone + 255.0 * shine).min(255.0);
            (body + (ink[j] - body) * 0.75 * edge) as u8
        });
        px.push(Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (a * 255.0) as u8));
    }
    let size = vec2(w as f32, h as f32) / s;
    Some((ColorImage::new([w, h], px), Rect::from_min_size(r.min, size)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(xs: [f64; 4], ys: [f64; 4], press: [f64; 4]) -> [Target; 4] {
        std::array::from_fn(|k| Target { x: xs[k], y: ys[k], press: press[k], barre: false })
    }

    /// Four fingers on four frets at the fifth position, on every string.
    #[test]
    fn a_position_is_played_with_bones_of_their_own_length() {
        for y in [-18.0, -7.0, 4.0, 18.0] {
            let t = targets([147.0, 176.0, 203.0, 229.0], [y; 4], [1.0; 4]);
            let b = pose(&t, 24.0, 1.0, 19.0, 400.0);
            for (k, j) in b.fingers.iter().enumerate() {
                assert!((j[3][0] - t[k].x).abs() < 1e-9 && (j[3][1] - y).abs() < 1e-9, "the tip is on its string");
                for i in 0..3 {
                    let l = len(sub(j[i + 1], j[i]));
                    assert!((l / BONES[k][i] - 1.0).abs() < 0.02, "string at {y}, finger {k}, bone {i}: {l:.1} mm");
                }
                assert!(j[1][2] > j[3][2] + 5.0 && j[2][2] > j[3][2], "it arches over the board: {j:?}");
            }
        }
    }

    #[test]
    fn a_lifted_finger_hovers_and_a_barre_lies_flat() {
        let mut t = targets([147.0, 176.0, 203.0, 229.0], [-18.0; 4], [1.0, 0.0, 0.0, 0.0]);
        let b = pose(&t, 24.0, 1.0, 19.0, 400.0);
        assert!(b.fingers[1][3][2] > b.fingers[0][3][2] + 7.0);
        t[0].barre = true;
        let j = pose(&t, 24.0, 1.0, 19.0, 400.0).fingers[0];
        assert!((j[2][2] - j[3][2]).abs() < 0.5 && (j[1][2] - j[3][2]).abs() < 0.5, "{j:?}");
    }

    #[test]
    fn overlapping_parts_are_no_more_solid_than_one() {
        let b = Blob { a: pos2(30.0, 50.0), b: pos2(70.0, 50.0), za: 0.0, zb: 0.0, ra: 12.0, rb: 12.0 };
        let clip = Rect::from_min_max(pos2(0.0, -100.0), pos2(100.0, 100.0));
        let alpha = |g: &[Vec<Blob>]| {
            let (img, at) = paint(g, clip, 1.0, None).unwrap();
            let (x, y) = ((50.0 - at.left()) as usize, (50.0 - at.top()) as usize);
            img.pixels()[y * img.resolution()[0] + x].a()
        };
        let one = alpha(&[vec![b]]);
        assert!((90..150).contains(&one), "see-through: {one}");
        assert_eq!(one, alpha(&[vec![b, b], vec![b], vec![b]]));
    }
}
