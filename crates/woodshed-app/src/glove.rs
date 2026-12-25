//! The hand as a body: a jointed skeleton with a real hand's proportions, and the painter that
//! turns it into one soft, rounded picture.
//!
//! The skeleton works in millimetres in the neck's space (see [`crate::camera`]). The palm is
//! rigid and comes up from behind the treble edge of the neck; the fingers grow out of it, bend
//! the way fingers do and come down on their strings from above. Skin is one surface: a finger
//! melts into the palm it grows from, and lies in front of its neighbour.

use crate::camera::{V3, add, dot, len, mul, sub, unit};
use eframe::egui::{Color32, ColorImage, Pos2, Rect, vec2};

/// Bone lengths, knuckle to the middle of the fingertip: index, middle, ring, little finger.
const BONES: [[f64; 3]; 4] = [[44.0, 26.0, 18.0], [48.0, 30.0, 19.0], [45.0, 28.0, 19.0], [35.0, 21.0, 16.0]];
/// Half a finger's thickness at the knuckle, middle joint, last joint and tip; and how the
/// fingers differ.
const THICK: [f64; 4] = [10.6, 9.7, 8.7, 7.7];
const FINGER_SIZE: [f64; 4] = [1.0, 1.04, 0.99, 0.87];
/// How far each knuckle sits toward the fingertips and out of the back of the hand: the knuckles
/// lie on an arch.
const ARCH: [(f64, f64); 4] = [(0.0, 0.0), (3.0, 1.6), (0.5, 0.6), (-6.0, -2.4)];
/// Knuckles to wrist, and half the thickness there.
const PALM: f64 = 84.0;
const WRIST: f64 = 10.5;

/// How the hand is held, for who is looking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stance {
    /// shown from the front: the wrist nearly straight, the arm leading away from the neck
    Shown,
    /// as the player sees it, looking down: the palm hangs behind the neck, the forearm comes up
    /// from under it, and the thumb rests over its near edge
    Own,
}

/// What a finger is asked to do.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    /// where the fingertip goes on the board
    pub x: f64,
    pub y: f64,
    /// 0 = lifted, 1 = pressing
    pub press: f64,
    /// 0 = on its tip, 1 = laid flat across the strings
    pub flat: f64,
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
    /// where the bone each finger goes on from meets the wrist
    pub wrist: [V3; 4],
    /// the skin between the fingers, and the forearm
    pub palm: Vec<Bone>,
    /// only where it is in sight
    pub thumb: Vec<Bone>,
}

fn mix(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

fn lerp(a: V3, b: V3, k: f64) -> V3 {
    add(a, mul(sub(b, a), k))
}

/// The bent finger from `root` to `tip`, bones `l`, its joints pushed out toward `back`.
fn bend(root: V3, tip: V3, l: [f64; 3], back: V3) -> [V3; 4] {
    let d = sub(tip, root);
    let want = len(d);
    // the chain in its own plane, the first bone along the axis, the joints turning by `c` and
    // half of `c`, as tendons make them
    let chain = |c: f64| {
        let (a1, a2) = (c, c * 1.5);
        let p1 = (l[0], 0.0);
        let p2 = (p1.0 + l[1] * a1.cos(), p1.1 - l[1] * a1.sin());
        (p1, p2, (p2.0 + l[2] * a2.cos(), p2.1 - l[2] * a2.sin()))
    };
    let reach = |c: f64| {
        let e = chain(c).2;
        e.0.hypot(e.1)
    };
    // never quite straight, never folded past what a joint allows
    let (mut lo, mut hi) = (0.12, 1.95);
    for _ in 0..30 {
        let c = (lo + hi) / 2.0;
        if reach(c) > want { lo = c } else { hi = c }
    }
    let (p1, p2, e) = chain(lo);
    // what the joints cannot do, the picture makes up for: it grows or shrinks a little
    let k = want / reach(lo).max(1e-9);
    let turn = e.1.atan2(e.0);
    // the plane of the finger: along root -> tip, and as much of `back` as is square to that
    let ux = unit(d);
    let up = unit(sub(back, mul(ux, dot(back, ux))));
    let place = |p: (f64, f64)| {
        let (s, c) = (-turn).sin_cos();
        let (x, y) = (p.0 * c - p.1 * s, p.0 * s + p.1 * c);
        add(root, add(mul(ux, x * k), mul(up, y * k)))
    };
    [root, place(p1), place(p2), tip]
}

/// The hand that puts its fingers on `t`. `half` is half the board's width there, `size` how
/// long the fingers are against an adult hand's, `spread` the distance between knuckles, and
/// `body` where the player's body is along the neck: the forearm comes from there.
pub fn pose(t: &[Target; 4], stance: Stance, half: f64, size: f64, spread: f64, body: f64) -> Body {
    let own = stance == Stance::Own;
    let weight = |k: usize| 0.2 + t[k].press;
    let sum: f64 = (0..4).map(weight).sum();
    let off = |k: usize| (k as f64 - 1.5) * spread;
    // the hand sits where its working fingers need it
    let cx = (0..4).map(|k| weight(k) * (t[k].x - off(k))).sum::<f64>() / sum;
    // to reach the low strings the wrist pushes the knuckles up to the edge of the board; for the
    // high ones it drops back behind it, and a finger laid flat needs it further back still
    let deep = ((0..4).map(|k| weight(k) * (half - t[k].y)).sum::<f64>() / sum / (2.0 * half)).clamp(0.0, 1.0);
    let flat = t.iter().map(|t| t.flat * t.press).fold(0.0, f64::max);
    let (far, near) = if own { ((45.0, -27.0), (13.0, 8.0)) } else { ((50.0, 4.0), (15.0, 8.0)) };
    let out = size * mix(mix(far.0, near.0, deep), 30.0, flat);
    let rise = size * mix(mix(far.1, near.1, deep), 0.0, flat);
    // the back of the hand slopes away behind the neck, as steeply as the fingers rise from it: a
    // knuckle hardly bends backwards. And the wrist trails toward the body
    let slope: f64 = if own { 1.2 } else { mix(mix(1.0, 0.9, deep), 0.5, flat) };
    let lean = ((body - cx) / 400.0).clamp(-0.4, 1.0) * 0.26;
    let (fwd0, back) = ([0.0, -slope.cos(), slope.sin()], [0.0, slope.sin(), slope.cos()]);
    let side0 = [1.0, 0.0, 0.0];
    let fwd = add(mul(fwd0, lean.cos()), mul(side0, -lean.sin()));
    let side = add(mul(side0, lean.cos()), mul(fwd0, lean.sin()));
    let mid = [cx, half + out, rise];
    // a point of the palm: along the knuckles, toward the fingertips, out of the back
    let palm_at = |u: f64, v: f64, w: f64| add(mid, add(mul(side, u), add(mul(fwd, v * size), mul(back, w * size))));
    let fingers: [[V3; 4]; 4] = std::array::from_fn(|k| {
        let root = palm_at(off(k), ARCH[k].0, ARCH[k].1);
        let r = THICK[3] * FINGER_SIZE[k] * size;
        let lifted = 1.0 - t[k].press;
        // a lifted finger relaxes toward its own knuckle and hovers
        let tip = [mix(t[k].x, root[0], 0.3 * lifted), t[k].y, 0.8 * r + 11.0 * size * lifted];
        // it bends toward the viewer: from the front, a finger runs straight from knuckle to tip
        let bent = bend(root, tip, BONES[k].map(|v| v * size), if own { back } else { [0.0, 0.0, 1.0] });
        // laid flat, it goes straight across the strings
        let straight = [root, lerp(root, tip, 0.48), lerp(root, tip, 0.79), tip];
        std::array::from_fn(|i| lerp(bent[i], straight[i], t[k].flat))
    });
    let r = |v: f64| v * size;
    // the bones of the back of the hand draw together toward the wrist
    let wrist = std::array::from_fn(|k| palm_at((k as f64 - 1.5) * 9.0 * size, -PALM, -2.5));
    let mut palm = Vec::new();
    for k in 0..3 {
        // the web the fingers part from
        let web = |j: usize| sub(lerp(fingers[j][0], fingers[j][1], 0.34), mul(back, r(3.5)));
        palm.push(Bone { a: web(k), b: web(k + 1), ra: r(6.8), rb: r(6.4) });
    }
    // and the forearm, which goes on out of the picture
    let arm = unit(if own { [0.2, 0.12, -1.0] } else { [0.1 + lean, 0.8, -0.6] });
    for u in [-1.0, 1.0] {
        let w = palm_at(11.5 * u * size, -PALM, -4.5);
        palm.push(Bone { a: w, b: add(w, add(mul(arm, r(430.0)), mul(side, r(9.0 * u)))), ra: r(13.0), rb: r(36.0) });
    }
    let thumb = if own {
        // from the wrist round the back of the neck, its tip on the near edge, toward the nut
        let j = [
            palm_at(-16.0 * size, -58.0, -10.0),
            [cx - r(6.0), r(2.0), -r(40.0)],
            [cx - r(17.0), -half - r(2.0), -r(25.0)],
            [cx - r(33.0), -half - r(7.0), -r(3.0)],
        ];
        flesh(&j, &[13.5, 12.0, 10.8, 8.8].map(r))
    } else {
        vec![]
    };
    Body { fingers, wrist, palm, thumb }
}

/// The flesh along a chain of joints: every bend is rounded, so it curves like a finger instead of
/// folding like a ruler, and is drawn in steps too fine to see.
fn flesh(j: &[V3], r: &[f64]) -> Vec<Bone> {
    // the bends at a bone's two ends may each take up half of it
    const BEND: f64 = 0.5;
    const STEP: f64 = 0.26;
    let mut line = vec![(j[0], r[0])];
    for i in 1..j.len() - 1 {
        let (back, on) = (len(sub(j[i - 1], j[i])), len(sub(j[i + 1], j[i])));
        // a long bone bends no more of itself than the short one after it
        let (u, v) = (BEND * (on / back.max(1e-9)).min(1.0), BEND);
        let (a, b) = (lerp(j[i], j[i - 1], u), lerp(j[i], j[i + 1], v));
        let (ra, rb) = (mix(r[i], r[i - 1], u), mix(r[i], r[i + 1], v));
        let turn = dot(unit(sub(j[i], j[i - 1])), unit(sub(j[i + 1], j[i]))).clamp(-1.0, 1.0).acos();
        let steps = (turn / STEP).ceil().clamp(1.0, 12.0) as usize;
        for s in 0..=steps {
            let u = s as f64 / steps as f64;
            let q = lerp(lerp(a, j[i], u), lerp(j[i], b, u), u);
            // the bend before may end where this one begins
            if line.last().is_none_or(|(l, _)| len(sub(q, *l)) > 1e-6) {
                line.push((q, mix(mix(ra, r[i], u), mix(r[i], rb, u), u)));
            }
        }
    }
    line.push((j[j.len() - 1], r[r.len() - 1]));
    line.windows(2).map(|w| Bone { a: w[0].0, b: w[1].0, ra: w[0].1, rb: w[1].1 }).collect()
}

impl Body {
    /// Finger `k` and the bone of the back of the hand it goes on from, as one: from the wrist to
    /// the tip.
    fn finger(&self, k: usize, size: f64) -> Vec<Bone> {
        let [a, b, c, d] = self.fingers[k];
        let thick = THICK.map(|v| v * FINGER_SIZE[k] * size);
        flesh(&[self.wrist[k], a, b, c, d], &[WRIST * size, thick[0], thick[1], thick[2], thick[3]])
    }
    /// Every piece of the hand that can be over the board, for its shadow.
    pub fn bones(&self, size: f64) -> Vec<Bone> {
        (0..4).flat_map(|k| self.finger(k, size)).chain(self.palm.iter().copied()).collect()
    }
}

/// A piece of the hand on screen: two balls and the skin stretched between them, `z` toward the
/// viewer, all in points.
#[derive(Clone, Copy, Debug)]
pub struct Blob {
    pub a: Pos2,
    pub b: Pos2,
    pub za: f32,
    pub zb: f32,
    pub ra: f32,
    pub rb: f32,
    /// how much of it is back of the hand (1) rather than finger (0), at its two ends
    pub back: [f32; 2],
}

/// The hand on screen.
pub struct Skin {
    pub palm: Vec<Blob>,
    /// the four fingers, each with its bone in the back of the hand, and the thumb if it is in sight
    pub fingers: Vec<Vec<Blob>>,
}

/// Puts the body on screen. `place` gives a point's place, how many points a millimetre takes
/// there, and its height toward the viewer in points.
pub fn skin(body: &Body, size: f64, place: &dyn Fn(V3) -> (Pos2, f64, f64)) -> Skin {
    let blob = |b: &Bone, back: [f64; 2]| {
        let ((pa, ka, da), (pb, kb, db)) = (place(b.a), place(b.b));
        Blob { a: pa, b: pb, za: da as f32, zb: db as f32, ra: (b.ra * ka) as f32, rb: (b.rb * kb) as f32, back: back.map(|v| v as f32) }
    };
    // a finger parts from the back of the hand at its knuckle, over this many millimetres
    let part = 22.0 * size;
    let chain = |bones: Vec<Bone>, knuckle: f64| -> Vec<Blob> {
        let mut at = 0.0;
        let back = |at: f64| (0.5 - (at - knuckle) / part).clamp(0.0, 1.0);
        bones
            .iter()
            .map(|b| {
                let from = at;
                at += len(sub(b.b, b.a));
                blob(b, [back(from), back(at)])
            })
            .collect()
    };
    let mut fingers: Vec<Vec<Blob>> = (0..4).map(|k| chain(body.finger(k, size), len(sub(body.fingers[k][0], body.wrist[k])))).collect();
    if !body.thumb.is_empty() {
        fingers.push(chain(body.thumb.clone(), 20.0 * size));
    }
    Skin { palm: body.palm.iter().map(|b| blob(b, [1.0; 2])).collect(), fingers }
}

impl Skin {
    /// Whether a point on finger `k`, `z` high, lies under another finger.
    pub fn covered(&self, k: usize, p: Pos2, z: f32) -> bool {
        self.fingers.iter().enumerate().filter(|f| f.0 != k).flat_map(|f| f.1).any(|b| {
            let (miss, level) = Part::new(b, Pos2::ZERO, 1.0).beside(p.x, p.y);
            miss < 0.0 && level > z
        })
    }
}

/// Pixels are worked out this many at a time, which lets the compiler use the processor's wide
/// registers.
const N: usize = 8;
type Row = [f32; N];

fn row<T>(f: impl Fn(usize) -> T) -> [T; N] {
    std::array::from_fn(f)
}

/// A [`Blob`] as a line with a thickness, in pixels.
#[derive(Clone, Copy)]
struct Part {
    a: [f32; 3],
    ba: [f32; 3],
    /// one over its length squared, in space and in the picture's plane
    inv: f32,
    flat: f32,
    r: f32,
    dr: f32,
    /// which of its balls a place on its skin belongs to: with a thinner end, not the one right
    /// beside it but one a little further back
    lean: (f32, f32),
    /// it points at the viewer more than across the picture
    steep: bool,
    /// see [`Blob::back`]: at its beginning, and how it changes along it
    back: f32,
    dback: f32,
    /// the way the curve it is a piece of runs at its two ends, and how much the skin faces that way
    /// there: the light sees the curve, not the pieces
    way: [[f32; 3]; 2],
    tilt: [f32; 2],
    /// the curve begins or ends here
    ends: [bool; 2],
}

/// What a row of the viewer's lines of sight meets first.
struct Top {
    /// how high that is; far below everything where they meet nothing
    z: Row,
    /// how far the line is outside its outline (negative: it goes into it)
    out: Row,
    /// what it belongs to: a bit for the back of the hand and one for each finger
    who: [u32; N],
    /// the part that comes closest: how far it is missed, and how high it is there
    miss: Row,
    level: Row,
}

/// How far a row of points is from a surface (negative: inside), and the first `K` parts of the
/// direction that surface faces, in the order z, x, y.
#[derive(Clone, Copy)]
struct Field<const K: usize> {
    d: Row,
    n: [Row; K],
    /// 0 on a finger, 1 on the back of the hand
    back: Row,
}

/// The order of a [`Field`]'s directions.
const AXES: [usize; 3] = [2, 0, 1];

impl Part {
    /// `o` is the picture's corner, `s` pixels to a point.
    fn new(b: &Blob, o: Pos2, s: f32) -> Part {
        let a = [(b.a.x - o.x) * s, (b.a.y - o.y) * s, b.za * s];
        let e = [(b.b.x - o.x) * s, (b.b.y - o.y) * s, b.zb * s];
        let ba = [e[0] - a[0], e[1] - a[1], e[2] - a[2]];
        let flat = ba[0] * ba[0] + ba[1] * ba[1];
        let up = ba[2] * ba[2];
        let inv = 1.0 / (flat + up).max(1e-3);
        let (r, dr) = (b.ra * s, (b.rb - b.ra) * s);
        let thins = (-dr * inv.sqrt()).clamp(-0.9, 0.9);
        let by = 1.0 / (1.0 - thins * thins);
        let lean = (-thins * r * inv.sqrt() * by, by);
        let way = ba.map(|v| v * inv.sqrt());
        Part {
            a,
            ba,
            inv,
            flat: 1.0 / flat.max(1e-3),
            r,
            dr,
            lean,
            steep: up > 0.5 * flat,
            back: b.back[0],
            dback: b.back[1] - b.back[0],
            way: [way; 2],
            tilt: [thins; 2],
            ends: [true; 2],
        }
    }

    /// The pieces of one curve.
    fn curve(b: &[Blob], o: Pos2, s: f32) -> Vec<Part> {
        let mut all: Vec<Part> = b.iter().map(|b| Part::new(b, o, s)).collect();
        for i in 1..all.len() {
            let (p, q) = (all[i - 1], all[i]);
            let way: [f32; 3] = std::array::from_fn(|k| p.way[1][k] + q.way[1][k]);
            let l = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt().max(1e-3);
            let (way, tilt) = (way.map(|v| v / l), 0.5 * (p.tilt[1] + q.tilt[1]));
            (all[i - 1].way[1], all[i - 1].tilt[1], all[i - 1].ends[1]) = (way, tilt, false);
            (all[i].way[0], all[i].tilt[0], all[i].ends[0]) = (way, tilt, false);
        }
        all
    }

    /// How far a row of the picture is from it, at least.
    fn rows(&self, y: f32) -> f32 {
        let (a, b) = (self.a[1], self.a[1] + self.ba[1]);
        (a.min(b) - y).max(y - a.max(b)) - self.r.max(self.r + self.dr)
    }

    /// How far a place in the picture is outside its outline, and how high it is there.
    fn beside(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = (x - self.a[0], y - self.a[1]);
        let h = ((x * self.ba[0] + y * self.ba[1]) * self.flat).clamp(0.0, 1.0);
        ((x - self.ba[0] * h).hypot(y - self.ba[1] * h) - self.r - self.dr * h, self.a[2] + self.ba[2] * h)
    }

    /// Where a viewer looking straight down first meets it, for the points less than `edge` outside
    /// its outline. `who` is what it is a part of.
    #[inline(always)]
    fn top(&self, x: &Row, y: &Row, edge: &Row, who: u32, o: &mut Top) {
        for i in 0..N {
            let (px, py) = (x[i] - self.a[0], y[i] - self.a[1]);
            let h = (px * self.ba[0] + py * self.ba[1]) * self.flat;
            let h = if h < 0.0 { 0.0 } else { h };
            let h = if h > 1.0 { 1.0 } else { h };
            let (dx, dy, r) = (px - self.ba[0] * h, py - self.ba[1] * h, self.r + self.dr * h);
            let (d2, at) = (dx * dx + dy * dy, self.a[2] + self.ba[2] * h);
            let q = r * r - d2;
            let q = if q > 0.0 { q } else { 0.0 };
            let (t, m) = (at + q.sqrt(), d2.sqrt() - r);
            let first = m < edge[i] && t > o.z[i];
            o.z[i] = if first { t } else { o.z[i] };
            o.out[i] = if first { m } else { o.out[i] };
            o.who[i] = if first { who } else { o.who[i] };
            let c = m < o.miss[i];
            o.miss[i] = if c { m } else { o.miss[i] };
            o.level[i] = if c { at } else { o.level[i] };
        }
        if self.steep {
            // the ball at its near end stands out above the rest
            let h = if self.ba[2] > 0.0 { 1.0 } else { 0.0 };
            let r = self.r + self.dr * h;
            for i in 0..N {
                let (dx, dy) = (x[i] - self.a[0] - self.ba[0] * h, y[i] - self.a[1] - self.ba[1] * h);
                let d2 = dx * dx + dy * dy;
                let q = r * r - d2;
                let q = if q > 0.0 { q } else { 0.0 };
                let (t, m) = (self.a[2] + self.ba[2] * h + q.sqrt(), d2.sqrt() - r);
                let first = m < edge[i] && t > o.z[i];
                o.z[i] = if first { t } else { o.z[i] };
                o.out[i] = if first { m } else { o.out[i] };
                o.who[i] = if first { who } else { o.who[i] };
            }
        }
    }

    /// Its surface, wherever that is nearer than what `o` has.
    #[inline(always)]
    fn join<const K: usize>(&self, x: &Row, y: &Row, z: &Row, o: &mut Field<K>) {
        for i in 0..N {
            let (px, py, pz) = (x[i] - self.a[0], y[i] - self.a[1], z[i] - self.a[2]);
            let h = (px * self.ba[0] + py * self.ba[1] + pz * self.ba[2]) * self.inv * self.lean.1 + self.lean.0;
            let h = if h < 0.0 { 0.0 } else { h };
            let h = if h > 1.0 { 1.0 } else { h };
            let v = [px - self.ba[0] * h, py - self.ba[1] * h, pz - self.ba[2] * h];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + 1e-6).sqrt();
            let d = l - self.r - self.dr * h;
            let near = d < o.d[i];
            o.d[i] = if near { d } else { o.d[i] };
            let back = self.back + self.dback * h;
            o.back[i] = if near { back } else { o.back[i] };
            let q = 1.0 / l;
            let mut n = [v[0] * q, v[1] * q, v[2] * q];
            if K == 3 {
                // for the light: from one end of the piece to the other it turns as the curve does
                let way = |k: usize| self.way[0][k] + (self.way[1][k] - self.way[0][k]) * h;
                let way = [way(0), way(1), way(2)];
                let has = n[0] * way[0] + n[1] * way[1] + n[2] * way[2];
                let tilt = self.tilt[0] + (self.tilt[1] - self.tilt[0]) * h;
                // a round end stays round
                let cap = (self.ends[0] && h <= 0.0) || (self.ends[1] && h >= 1.0);
                let by = if cap { 0.0 } else { tilt - has };
                n = [n[0] + way[0] * by, n[1] + way[1] * by, n[2] + way[2] * by];
                let q = 1.0 / (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] + 1e-6).sqrt();
                n = [n[0] * q, n[1] * q, n[2] * q];
            }
            for k in 0..K {
                let n = n[AXES[k]];
                o.n[k][i] = if near { n } else { o.n[k][i] };
            }
        }
    }
}

impl<const K: usize> Field<K> {
    const NONE: Field<K> = Field { d: [1e6; N], n: [[0.0; N]; K], back: [0.0; N] };

    /// Two surfaces as one, melting together where they are within `k` of each other; `seam` is how
    /// dark a crease between them is. The directions come out shorter where little light comes back.
    #[inline(always)]
    fn melt(&mut self, b: &Field<K>, k: &Row, seam: &Row) {
        for i in 0..N {
            let (da, db, k) = (self.d[i], b.d[i], k[i]);
            let h = 0.5 + (da - db) * 0.5 / k;
            let h = if h < 0.0 { 0.0 } else { h };
            let h = if h > 1.0 { 1.0 } else { h };
            self.d[i] = da + (db - da) * h - k * h * (1.0 - h);
            // eased in and out, so that the light shows no line where the melting begins
            let e = h * h * (3.0 - 2.0 * h);
            // there is a crease where they face apart, and none where one lies in the other. (The
            // search for the surface uses one direction, and needs its true length.)
            let light = if K == 3 {
                let same = self.n[0][i] * b.n[0][i] + self.n[1][i] * b.n[1][i] + self.n[2][i] * b.n[2][i];
                let apart = if same < 0.0 { 1.0 } else { 1.0 - same };
                1.0 - seam[i] * apart * 4.0 * e * (1.0 - e)
            } else {
                1.0
            };
            for j in 0..K {
                self.n[j][i] = (self.n[j][i] + (b.n[j][i] - self.n[j][i]) * e) * light;
            }
            self.back[i] += (b.back[i] - self.back[i]) * e;
        }
    }
}

/// The parts that matter around some place.
#[derive(Default)]
struct Near {
    palm: Vec<Part>,
    fingers: Vec<Vec<Part>>,
    /// how softly the hand flows, and two fingers touch (pixels)
    flow: f32,
    touch: f32,
}

impl Near {
    /// What the lines of sight meet first, without the outlines in `shown`; and how high the back of
    /// the hand and the fingers are where a line comes closest to them.
    fn meet(&self, x: &Row, y: &Row, shown: &[u32; N]) -> (Top, [Row; 2]) {
        let mut top = Top { z: [-1e5; N], out: [1e6; N], who: [0; N], miss: [1e6; N], level: [0.0; N] };
        let mut back = top.level;
        for (k, parts) in std::iter::once(&self.palm).chain(&self.fingers).enumerate() {
            // An outline less than half a pixel away still runs through the pixel. A finger is not
            // behind its own outline, but can be once more, further along, where it fills the pixel
            let edge = shown.map(|s| if s >> k & 1 == 0 { 0.5 } else { -0.5 });
            parts.iter().for_each(|p| p.top(x, y, &edge, 1 << k, &mut top));
            if k == 0 {
                back = std::mem::replace(&mut top.level, [0.0; N]);
                top.miss = [1e6; N];
            }
        }
        let fingers = top.level;
        (top, [back, fingers])
    }

    fn field<const K: usize>(&self, x: &Row, y: &Row, z: &Row) -> Field<K> {
        let mut hand = Field::<K>::NONE;
        let mut first = true;
        for f in self.fingers.iter().filter(|f| !f.is_empty()) {
            // a finger is one curve: its pieces go on from each other
            let mut one = Field::<K>::NONE;
            f.iter().for_each(|p| p.join(x, y, z, &mut one));
            if std::mem::take(&mut first) {
                hand = one;
                continue;
            }
            // fingers lie side by side, or one over the other; the back of the hand is one surface
            let back = row(|i| if one.back[i] < hand.back[i] { one.back[i] } else { hand.back[i] });
            let soft = row(|i| self.touch + (self.flow - self.touch) * back[i]);
            let seam = row(|i| 0.7 * (1.0 - back[i]));
            hand.melt(&one, &soft, &seam);
        }
        // the skin between the fingers, and the arm
        for p in &self.palm {
            let mut one = Field::<K>::NONE;
            p.join(x, y, z, &mut one);
            if std::mem::take(&mut first) {
                hand = one;
            } else {
                hand.melt(&one, &[self.flow; N], &[0.0; N]);
            }
        }
        hand
    }
}

/// Light from the upper left, over the viewer's shoulder.
const LIGHT: [f32; 3] = [-0.43, -0.55, 0.716];
/// Halfway between the light and the eye.
const SHINE: [f32; 3] = [-0.232, -0.297, 0.926];
/// The picture is never larger than this on a side (pixels), whatever is asked for.
const MAX_SIDE: f32 = 1600.0;
/// The picture is worked out in squares of this many pixels; each looks at the parts around it.
const TILE: usize = 8;
/// Less than this of a pixel is not worth filling.
const REST: f32 = 0.02;

/// What stands in the hand's way: how high it is at a point, on the scale of [`Blob`]'s `z`, and how
/// much of the point it covers (0..1). The hand is hidden where it is lower.
pub type Front<'a> = &'a (dyn Fn(Pos2) -> (f32, f32) + Sync);

/// Paints the hand, everything inside `clip`, at `scale` pixels to a point. `solid` is how much of
/// what is under it it hides. Returns the picture and its place.
pub fn paint(skin: &Skin, front: Front, clip: Rect, scale: f32, solid: f32) -> Option<(ColorImage, Rect)> {
    let (palm, fingers) = (&skin.palm, &skin.fingers);
    let mut bound = Rect::NOTHING;
    for b in palm.iter().chain(fingers.iter().flatten()) {
        bound = bound.union(Rect::from_center_size(b.a, vec2(2.0, 2.0) * (b.ra + 2.0)));
        bound = bound.union(Rect::from_center_size(b.b, vec2(2.0, 2.0) * (b.rb + 2.0)));
    }
    let r = bound.intersect(clip);
    if !r.is_finite() || r.width() < 1.0 || r.height() < 1.0 {
        return None;
    }
    let s = scale.min(MAX_SIDE / r.width().max(r.height()));
    let tiles = |v: f32| (v * s).ceil() as usize / TILE + 1;
    let (tw, th) = (tiles(r.width()), tiles(r.height()));
    let (w, h) = (tw * TILE, th * TILE);
    // a finger's thickness is the measure of everything soft about the hand
    let thickest = |b: &mut dyn Iterator<Item = &Blob>| b.map(|b| b.rb * s).fold(1.0, f32::max);
    let thick =
        if fingers.is_empty() { thickest(&mut palm.iter()) } else { thickest(&mut fingers.iter().flatten().filter(|b| b.back[1] == 0.0)) };
    let palm: Vec<Part> = palm.iter().map(|b| Part::new(b, r.min, s)).collect();
    let fingers: Vec<Vec<Part>> = fingers.iter().map(|f| Part::curve(f, r.min, s)).collect();

    let look = Look { thick, solid, corner: r.min, scale: s, front };
    let mut px = vec![Color32::TRANSPARENT; w * h];
    let band = |ty: usize, band: &mut [Color32]| {
        let empty = || Near { fingers: vec![Vec::new(); fingers.len()], flow: 0.9 * thick, touch: 0.22 * thick, ..Default::default() };
        // everything that shapes the skin in a square, and what may shade it, which is more: first
        // what is near this row of them
        let (mut near, mut wide) = (empty(), empty());
        let mid = 0.71 * TILE as f32;
        let (shapes, reach) = (mid + near.flow, mid + 1.4 * thick);
        let cy = (ty * TILE + TILE / 2) as f32;
        let level = |all: &[Part]| -> Vec<Part> { all.iter().filter(|p| p.rows(cy) < reach).copied().collect() };
        let (palm, fingers) = (level(&palm), fingers.iter().map(|f| level(f)).collect::<Vec<_>>());
        for tx in 0..tw {
            let cx = (tx * TILE + TILE / 2) as f32;
            let mut any = false;
            let mut pick = |to: &mut Vec<Part>, all: &mut Vec<Part>, from: &[Part], show: f32| {
                to.clear();
                all.clear();
                for p in from {
                    let (d, _) = p.beside(cx, cy);
                    any |= d < mid + show * thick;
                    if d < reach {
                        all.push(*p);
                    }
                    if d < shapes {
                        to.push(*p);
                    }
                }
            };
            pick(&mut near.palm, &mut wide.palm, &palm, 0.75);
            for ((to, all), f) in near.fingers.iter_mut().zip(&mut wide.fingers).zip(&fingers) {
                pick(to, all, f, 0.5);
            }
            if !any {
                continue;
            }
            for y in 0..TILE {
                let at = y * w + tx * TILE;
                shade(&near, &wide, &look, (tx * TILE) as f32, (ty * TILE + y) as f32, &mut band[at..at + TILE]);
            }
        }
    };
    // the rows of squares are dealt out to a few threads
    let hands = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4);
    let mut deal: Vec<Vec<(usize, &mut [Color32])>> = (0..hands).map(|_| Vec::new()).collect();
    for (ty, rows) in px.chunks_mut(w * TILE).enumerate() {
        deal[ty % hands].push((ty, rows));
    }
    std::thread::scope(|on| {
        let mut deal = deal.into_iter();
        let mine = deal.next();
        for part in deal {
            on.spawn(|| part.into_iter().for_each(|(ty, rows)| band(ty, rows)));
        }
        mine.into_iter().flatten().for_each(|(ty, rows)| band(ty, rows));
    });
    Some((ColorImage::new([w, h], px), Rect::from_min_size(r.min, vec2(w as f32, h as f32) / s)))
}

/// What is the same all over the picture.
struct Look<'a> {
    /// a finger's thickness (pixels)
    thick: f32,
    solid: f32,
    corner: Pos2,
    scale: f32,
    front: Front<'a>,
}

/// A row of pixels: `near` is what shapes the skin there, `wide` what shades it too.
fn shade(near: &Near, wide: &Near, look: &Look, x0: f32, y0: f32, out: &mut [Color32]) {
    let x = row(|i| x0 + i as f32 + 0.5);
    let y = [y0 + 0.5; N];
    // An outline fills its pixels only in part, and leaves the rest of them to what lies behind it.
    let (mut px, mut rest, mut shown) = ([[0.0; 4]; N], [1.0; N], [0; N]);
    for turn in 0..3 {
        let (mut top, levels) = near.meet(&x, &y, &shown);
        let met = top.z.map(|z| z > -1e4);
        if turn == 0 && met.contains(&false) {
            // where no part lies under the pixel, there may still be skin between those beside it:
            // look for the height at which they come closest, near the back of the hand, near the
            // fingers, or between the two
            let mut least = [1e6; N];
            for u in [0.0, 1.0, 0.5] {
                let at = row(|i| levels[0][i] + (levels[1][i] - levels[0][i]) * u);
                let d = near.field::<0>(&x, &y, &at).d;
                for i in 0..N {
                    if !met[i] && d[i] < least[i] {
                        (least[i], top.z[i]) = (d[i], at[i]);
                    }
                }
            }
        }
        let ask = row(|i| rest[i] > REST && (met[i] || turn == 0));
        if !ask.contains(&true) {
            break;
        }
        let Some(skin) = layer(near, wide, look, (&x, &y), &top, ask) else { break };
        for i in (0..N).filter(|&i| ask[i]) {
            px[i] = std::array::from_fn(|k| px[i][k] + rest[i] * skin.px[i][k]);
            rest[i] *= 1.0 - skin.cover[i];
            shown[i] |= top.who[i];
        }
        if rest.iter().all(|&r| r <= REST) {
            break;
        }
    }
    for (to, [r, g, b, a]) in out.iter_mut().zip(px) {
        if a > 0.0 {
            *to = Color32::from_rgba_premultiplied(r as u8, g as u8, b as u8, a as u8);
        }
    }
}

/// A surface as a row of pixels shows it.
struct Layer {
    /// how much of each pixel it covers
    cover: Row,
    /// its colour, for as much of the pixel as it covers and of what is under it as it hides
    px: [[f32; 4]; N],
}

/// The skin where the lines of sight meet the hand, or come closest to it. Only the pixels in `ask`
/// have to come out right. None if there is no skin in the row.
fn layer(near: &Near, wide: &Near, look: &Look, (x, y): (&Row, &Row), top: &Top, ask: [bool; N]) -> Option<Layer> {
    let Look { thick, solid, .. } = *look;
    let (mut z, mut under) = (top.z, top.out.map(|m| m < 0.0));
    // from inside the hand up to its skin, which is a little higher where parts melt together
    let mut close = [1e6f32; N];
    for turn in 0..7 {
        let skin = near.field::<1>(x, y, &z);
        let mut there = true;
        for i in 0..N {
            let (d, nz) = (skin.d[i], skin.n[0][i]);
            close[i] = if d < close[i] { d } else { close[i] };
            under[i] |= d < 0.0;
            let step = if under[i] { d / if nz > 0.35 { nz } else { 0.35 } } else { nz * (d + 0.7 * thick) };
            z[i] -= step;
            // there, or as near as it gets, or nothing there
            there &= !ask[i]
                || if under[i] { d.abs() < 0.15 } else { step.abs() < 0.15 || close[i] > 0.4 * thick || turn > 1 && close[i] > 0.5 };
        }
        if there {
            break;
        }
    }
    if close.iter().all(|&c| c > 0.5) {
        return None;
    }
    let skin = near.field::<3>(x, y, &z);
    let q = row(|i| 1.0 / (skin.n[0][i] * skin.n[0][i] + skin.n[1][i] * skin.n[1][i] + skin.n[2][i] * skin.n[2][i] + 1e-6).sqrt());
    let n: [Row; 3] = std::array::from_fn(|k| row(|i| skin.n[(k + 1) % 3][i] * q[i]));
    // where two surfaces that face apart meet, what they have in common is little: that is how
    // little light such a crease sends back
    let common = q.map(|q| (1.0 / q).min(1.0));
    // how open the place is: a crease gets less light
    let reach = 0.65 * thick;
    let open = wide.field::<0>(&row(|i| x[i] + n[0][i] * reach), &row(|i| y[i] + n[1][i] * reach), &row(|i| z[i] + n[2][i] * reach)).d;
    let mut out = Layer { cover: [0.0; N], px: [[0.0; 4]; N] };
    for i in 0..N {
        // how much of the pixel is skin: at an outline it is seen edge on, and fills it in part
        let nz = n[2][i].max(0.0);
        let cover = (0.5 - top.out[i]).max(0.5 - close[i] + 0.4 * thick * nz * nz).clamp(0.0, 1.0);
        if cover <= 0.0 || close[i] > 0.5 {
            continue;
        }
        out.cover[i] = cover;
        let (height, covers) = (look.front)(look.corner + vec2(x[i], y[i]) / look.scale);
        let cover = cover * (1.0 - covers * (height * look.scale - z[i] + 0.5).clamp(0.0, 1.0));
        let open = (open[i] / reach).clamp(0.0, 1.0);
        let n = [n[0][i], n[1][i], nz].map(|v| v * common[i]);
        let nz = n[2];
        let face = |l: [f32; 3]| n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
        let lit = ((face(LIGHT) + 0.3) / 1.3).clamp(0.0, 1.0) * (0.3 + 0.7 * open);
        let shine = 0.16 * face(SHINE).max(0.0).powi(16) * open;
        // it darkens where it turns away from the eye, which draws its outline
        let rim = ((0.45 - nz) / 0.45).clamp(0.0, 1.0);
        let hides = solid + (1.0 - solid) * (0.5 * rim + 0.4 * (1.0 - open));
        // what can be seen through still catches the light
        let bright = cover * hides.powf(0.6);
        let c: [f32; 3] = std::array::from_fn(|k| {
            let (lo, mid, hi) = ([84.0, 58.0, 47.0][k], [205.0, 172.0, 143.0][k], [252.0, 240.0, 220.0][k]);
            let body = if lit < 0.5 { lo + (mid - lo) * 2.0 * lit } else { mid + (hi - mid) * (2.0 * lit - 1.0) };
            let body = body + (255.0 - body) * shine;
            (body + ([46.0, 28.0, 22.0][k] - body) * 0.75 * rim * rim) * bright
        });
        out.px[i] = [c[0], c[1], c[2], cover * hides * 255.0];
    }
    Some(out)
}

/// The shadow the hand throws, as soft as it is high: each blob is where a part's shadow falls,
/// with the softness of its edge at both ends. `on` says where there is something to fall on.
pub fn shadow(blobs: &[(Blob, f32, f32)], clip: Rect, on: &dyn Fn(Pos2) -> bool) -> Option<(ColorImage, Rect)> {
    let mut bound = Rect::NOTHING;
    for (b, sa, sb) in blobs {
        bound = bound.union(Rect::from_center_size(b.a, vec2(2.0, 2.0) * (b.ra + sa)));
        bound = bound.union(Rect::from_center_size(b.b, vec2(2.0, 2.0) * (b.rb + sb)));
    }
    let r = bound.intersect(clip);
    if !r.is_finite() || r.width() < 1.0 || r.height() < 1.0 {
        return None;
    }
    // it is soft: a third of the screen's resolution shows all there is
    const S: f32 = 1.0 / 3.0;
    let (w, h) = ((r.width() * S).ceil() as usize + 1, (r.height() * S).ceil() as usize + 1);
    let mut dark = vec![0.0f32; w * h];
    for (b, sa, sb) in blobs {
        let p = Part::new(&Blob { za: 0.0, zb: 0.0, ..*b }, r.min, S);
        let (ex, ey) = (p.a[0] + p.ba[0], p.a[1] + p.ba[1]);
        let m = p.r.max(p.r + p.dr) + sa.max(*sb) * S + 1.0;
        let span = |a: f32, b: f32, n: usize| ((a.min(b) - m).max(0.0) as usize).min(n)..((a.max(b) + m).max(0.0) as usize + 1).min(n);
        for y in span(p.a[1], ey, h) {
            for x in span(p.a[0], ex, w) {
                let (px, py) = (x as f32 + 0.5 - p.a[0], y as f32 + 0.5 - p.a[1]);
                let u = ((px * p.ba[0] + py * p.ba[1]) * p.flat).clamp(0.0, 1.0);
                let d = (px - p.ba[0] * u).hypot(py - p.ba[1] * u) - p.r - p.dr * u;
                let soft = (sa + (sb - sa) * u) * S;
                let k = (0.5 - 0.5 * d / soft.max(0.4)).clamp(0.0, 1.0);
                // the higher it is, the fainter
                let k = k * k * (3.0 - 2.0 * k) / (1.0 + 0.09 * soft);
                let to = &mut dark[y * w + x];
                *to = to.max(k);
            }
        }
    }
    let img = dark.iter().enumerate().map(|(i, &d)| {
        let p = r.min + vec2((i % w) as f32 + 0.5, (i / w) as f32 + 0.5) / S;
        Color32::from_black_alpha(if on(p) { (d * 150.0) as u8 } else { 0 })
    });
    Some((ColorImage::new([w, h], img.collect()), Rect::from_min_size(r.min, vec2(w as f32, h as f32) / S)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    fn targets(xs: [f64; 4], ys: [f64; 4], press: [f64; 4]) -> [Target; 4] {
        std::array::from_fn(|k| Target { x: xs[k], y: ys[k], press: press[k], flat: 0.0 })
    }
    fn held(t: &[Target; 4], stance: Stance) -> Body {
        pose(t, stance, 24.0, 1.0, 19.0, 400.0)
    }
    const BOTH: [Stance; 2] = [Stance::Shown, Stance::Own];

    /// Four fingers on the frets of the fifth position.
    const FIFTH: [f64; 4] = [147.0, 176.0, 203.0, 229.0];

    #[test]
    fn a_position_is_played_with_bones_of_their_own_length() {
        for (stance, y) in BOTH.into_iter().flat_map(|s| [-18.0, -7.0, 4.0, 18.0].map(|y| (s, y))) {
            let t = targets(FIFTH, [y; 4], [1.0; 4]);
            for (k, j) in held(&t, stance).fingers.iter().enumerate() {
                assert!((j[3][0] - t[k].x).abs() < 1e-9 && (j[3][1] - y).abs() < 1e-9, "the tip is on its string");
                for i in 0..3 {
                    let l = len(sub(j[i + 1], j[i]));
                    assert!((l / BONES[k][i] - 1.0).abs() < 0.03, "{stance:?}, string at {y}, finger {k}, bone {i}: {l:.1} mm");
                }
                assert!(j[1][2].max(j[2][2]) > j[3][2] + 5.0, "it comes down on the string from above: {j:?}");
            }
        }
    }

    #[test]
    fn the_palm_stays_off_the_strings_and_the_fingers_side_by_side() {
        for (stance, y) in BOTH.into_iter().flat_map(|s| [-18.0, 0.0, 18.0].map(|y| (s, y))) {
            let b = held(&targets(FIFTH, [y; 4], [1.0; 4]), stance);
            for k in 0..4 {
                assert!(b.fingers[k][0][1] > 24.0, "string at {y}: knuckle {k} is past the treble edge");
                for j in 0..if k > 0 { 4 } else { 0 } {
                    assert!(b.fingers[k][j][0] > b.fingers[k - 1][j][0] + 10.0, "string at {y}: finger {k} crosses the one before");
                }
            }
            // the strings end 4 mm inside the board's edge
            assert!(b.palm.iter().all(|p| p.a[1].min(p.b[1]) - p.ra.max(p.rb) > -10.0 && p.b[1] > 5.0), "{stance:?}, {y}");
            assert!((0..4).all(|k| b.fingers[k][0][1].min(b.wrist[k][1]) - THICK[0] > 5.0), "{stance:?}, {y}");
        }
    }

    #[test]
    fn a_knuckle_does_not_bend_backwards() {
        // how steeply a bone rises from the board, seen along the neck
        let rise = |v: V3| v[2].atan2(-v[1]).to_degrees();
        for (stance, y) in BOTH.into_iter().flat_map(|s| [-20.0, -12.0, -4.0, 4.0, 12.0, 20.0].map(|y| (s, y))) {
            let b = held(&targets(FIFTH, [y; 4], [1.0; 4]), stance);
            for (k, j) in b.fingers.iter().enumerate() {
                let by = rise(sub(j[1], j[0])) - rise(sub(j[0], b.wrist[k]));
                assert!((-40.0..15.0).contains(&by), "{stance:?}, string at {y}, finger {k}: {by:.0} degrees");
            }
        }
    }

    #[test]
    fn a_lifted_finger_hovers_and_a_barre_lies_flat() {
        let mut t = targets(FIFTH, [-18.0; 4], [1.0, 0.0, 0.0, 0.0]);
        let b = held(&t, Stance::Shown);
        assert!(b.fingers[1][3][2] > b.fingers[0][3][2] + 7.0);
        t[0].flat = 1.0;
        let j = held(&t, Stance::Shown).fingers[0];
        // straight: no joint off the line from the knuckle to the tip
        let along = unit(sub(j[3], j[0]));
        for q in [j[1], j[2]] {
            let d = sub(q, j[0]);
            assert!(len(sub(d, mul(along, dot(d, along)))) < 1e-6);
        }
        assert!((j[0][2] - j[3][2]).abs() < 12.0, "and level with the strings: {j:?}");
    }

    #[test]
    fn in_the_players_own_view_the_thumb_is_over_the_near_edge() {
        let t = targets(FIFTH, [0.0; 4], [1.0; 4]);
        assert!(held(&t, Stance::Shown).thumb.is_empty(), "from the front it is behind the neck");
        let b = held(&t, Stance::Own);
        let (root, tip) = (b.thumb[0].a, b.thumb[b.thumb.len() - 1].b);
        assert!(root[1] > 24.0 && root[2] < -30.0, "it starts at the wrist, behind the neck: {root:?}");
        assert!(tip[1] < -24.0 && tip[2] > -10.0, "and comes round to the bass side: {tip:?}");
        // it goes round the neck, not through it: a guitar's is about 22 mm deep, and round at the back
        for q in &b.thumb {
            let out = (q.b[1] / 24.0).hypot(q.b[2] / 22.0);
            assert!(out > 1.2, "{q:?}");
        }
    }

    #[test]
    fn a_finger_is_one_curve_from_knuckle_to_tip() {
        let j = held(&targets(FIFTH, [0.0; 4], [1.0; 4]), Stance::Shown).fingers[1];
        let f = flesh(&j, &THICK);
        assert_eq!((f[0].a, f[f.len() - 1].b), (j[0], j[3]));
        for w in f.windows(2) {
            assert_eq!((w[0].b, w[0].rb), (w[1].a, w[1].ra), "no gaps, no steps");
            let turn = dot(unit(sub(w[0].b, w[0].a)), unit(sub(w[1].b, w[1].a)));
            assert!(turn > 0.6, "it never folds sharply: {turn}");
        }
    }

    // ------------------------------------------------------------------ the picture

    fn ball(x: f32, y: f32, z: f32, r: f32) -> Blob {
        Blob { a: pos2(x, y), b: pos2(x, y), za: z, zb: z, ra: r, rb: r, back: [0.0; 2] }
    }
    fn rod(a: (f32, f32), b: (f32, f32), z: f32, r: f32) -> Blob {
        Blob { a: pos2(a.0, a.1), b: pos2(b.0, b.1), za: z, zb: z, ra: r, rb: r, back: [0.0; 2] }
    }
    /// A picture of parts with nothing in front of them.
    fn picture(palm: &[Blob], fingers: &[Vec<Blob>], scale: f32, solid: f32) -> Option<(ColorImage, Rect)> {
        paint(&Skin { palm: palm.to_vec(), fingers: fingers.to_vec() }, &|_| (0.0, 0.0), clip(), scale, solid)
    }
    fn clip() -> Rect {
        Rect::from_min_max(pos2(0.0, -100.0), pos2(200.0, 100.0))
    }
    /// The picture's colour at a point.
    fn at(p: &(ColorImage, Rect), x: f32, y: f32) -> Color32 {
        let [w, h] = p.0.resolution();
        let s = w as f32 / p.1.width();
        let (i, j) = (((x - p.1.left()) * s) as usize, ((y - p.1.top()) * s) as usize);
        if i < w && j < h && x >= p.1.left() && y >= p.1.top() { p.0.pixels()[j * w + i] } else { Color32::TRANSPARENT }
    }

    #[test]
    fn it_is_as_solid_as_asked_and_overlapping_parts_are_no_more_solid_than_one() {
        let b = rod((30.0, 50.0), (70.0, 50.0), 0.0, 12.0);
        for solid in [0.3, 0.6, 1.0] {
            let one = at(&picture(&[], &[vec![b]], 1.0, solid).unwrap(), 50.0, 50.0).a() as f32 / 255.0;
            assert!((one - solid).abs() < 0.06, "asked for {solid}, got {one}");
            let three = at(&picture(&[], &[vec![b, b], vec![b], vec![b]], 1.0, solid).unwrap(), 50.0, 50.0).a() as f32 / 255.0;
            assert!((three - one).abs() < 0.05, "{three} against {one}");
        }
    }

    #[test]
    fn the_outline_is_where_the_flesh_ends() {
        for scale in [1.0, 2.0] {
            let p = picture(&[], &[vec![rod((40.0, 0.0), (90.0, 0.0), 5.0, 14.0)]], scale, 0.6).unwrap();
            for (x, y, skin) in [
                (60.5, 12.5, true),
                (60.5, -12.5, true),
                (60.5, 15.5, false),
                (28.0, 0.5, true),
                (24.5, 0.5, false),
                (102.0, 0.5, true),
                (105.5, 0.5, false),
            ] {
                assert_eq!(at(&p, x, y).a() > 60, skin, "scale {scale}: at {x}, {y}");
            }
        }
    }

    #[test]
    fn skin_runs_on_from_the_palm_into_a_finger() {
        // a finger rising out of a broad palm: no gap, no dark seam where they meet
        let palm = [rod((40.0, 0.0), (100.0, 0.0), 0.0, 20.0)];
        let finger = vec![Blob { a: pos2(100.0, 0.0), b: pos2(160.0, 0.0), za: 0.0, zb: 6.0, ra: 13.0, rb: 11.0, back: [1.0, 0.0] }];
        let p = picture(&palm, &[finger], 1.0, 1.0).unwrap();
        let line: Vec<Color32> = (50..160).map(|x| at(&p, x as f32 + 0.5, 0.5)).collect();
        assert!(line.iter().all(|c| c.a() > 240), "no gap");
        for w in line.windows(2) {
            assert!(w[0].g().abs_diff(w[1].g()) < 14, "a step in the shading: {w:?}");
        }
    }

    #[test]
    fn what_is_nearer_the_eye_hides_what_is_behind_it() {
        // two crossed fingers: the shading along the upper one is that of a finger on its own
        let (upper, lower) = (rod((30.0, 0.0), (120.0, 0.0), 40.0, 10.0), rod((75.0, -45.0), (75.0, 45.0), 0.0, 10.0));
        let both = picture(&[], &[vec![lower], vec![upper]], 1.0, 1.0).unwrap();
        let alone = picture(&[], &[vec![upper]], 1.0, 1.0).unwrap();
        for x in [50.5, 75.5, 100.5] {
            assert!(at(&both, x, 0.5).g().abs_diff(at(&alone, x, 0.5).g()) < 6, "at {x}");
        }
        assert!(at(&both, 75.5, 30.5).a() > 240 && at(&alone, 75.5, 30.5).a() == 0);
    }

    #[test]
    fn there_is_no_gap_along_the_edge_of_a_finger_over_the_palm() {
        // a pixel that a finger covers in part shows what is behind it in the rest, not the board
        let palm = rod((20.0, 0.0), (180.0, 0.0), -60.0, 40.0);
        let finger = rod((80.0, -80.0), (120.0, 80.0), 40.0, 10.0);
        for scale in [0.7, 1.0, 2.0] {
            let p = picture(&[palm], &[vec![finger]], scale, 1.0).unwrap();
            let thinnest = (45..155).flat_map(|x| (-34..34).map(move |y| (x, y))).map(|(x, y)| at(&p, x as f32 + 0.5, y as f32 + 0.5).a());
            assert!(thinnest.min().unwrap() > 250, "at scale {scale}");
        }
    }

    #[test]
    fn an_outline_has_no_steps() {
        // over the board, the back of the hand and another finger: a small picture is a large one
        // seen from further away
        let palm = rod((20.0, 3.0), (180.0, -4.0), -60.0, 40.0);
        let finger = |x: f32, z: f32, r: f32| vec![rod((x, -80.0), (x + 25.0, 80.0), z, r)];
        let fingers = [finger(45.0, 40.0, 12.0), finger(60.0, 20.0, 11.0), finger(120.0, 40.0, 9.0)];
        let (small, large) = (picture(&[palm], &fingers, 1.0, 1.0).unwrap().0, picture(&[palm], &fingers, 4.0, 1.0).unwrap().0);
        let ([w, h], [wide, tall]) = (small.resolution(), large.resolution());
        let mut off: Vec<f32> = Vec::new();
        for (i, j) in (0..h.min(tall / 4)).flat_map(|j| (0..w.min(wide / 4)).map(move |i| (i, j))) {
            for k in 0..4 {
                let block = (0..16).map(|b| large.pixels()[(4 * j + b / 4) * wide + 4 * i + b % 4].to_array()[k] as f32);
                off.push((small.pixels()[j * w + i].to_array()[k] as f32 - block.sum::<f32>() / 16.0).abs());
            }
        }
        off.sort_by(f32::total_cmp);
        let at = |share: f32| off[((off.len() - 1) as f32 * share) as usize];
        assert!(at(0.99) < 10.0 && at(0.999) < 35.0 && at(1.0) < 60.0, "{:.1}, {:.1}, {:.1}", at(0.99), at(0.999), at(1.0));
    }

    #[test]
    fn the_neck_hides_what_is_behind_it_and_nothing_else() {
        // an arm rising from below the neck to above it, and a neck across the right half
        let arm = Blob { a: pos2(60.0, 60.0), b: pos2(60.0, -60.0), za: -50.0, zb: 50.0, ra: 15.0, rb: 15.0, back: [0.0; 2] };
        let neck = |p: Pos2| (0.0, if p.x > 60.0 { 1.0 } else { 0.0 });
        let p = paint(&Skin { palm: vec![arm], fingers: vec![] }, &neck, clip(), 1.0, 1.0).unwrap();
        assert!(at(&p, 52.5, 50.5).a() > 200 && at(&p, 52.5, -50.5).a() > 200, "beside the neck it is in sight");
        assert_eq!(at(&p, 68.5, 50.5).a(), 0, "below it, hidden");
        assert!(at(&p, 68.5, -50.5).a() > 200, "above it, in front");
    }

    #[test]
    fn a_shadow_is_softer_and_fainter_the_higher_the_hand() {
        let near = shadow(&[(ball(60.0, 0.0, 0.0, 15.0), 2.0, 2.0)], clip(), &|_| true).unwrap();
        let far = shadow(&[(ball(60.0, 0.0, 0.0, 15.0), 18.0, 18.0)], clip(), &|_| true).unwrap();
        assert!(at(&near, 60.0, 0.0).a() > at(&far, 60.0, 0.0).a() + 20);
        assert!(at(&near, 60.0, 24.0).a() < 5 && at(&far, 60.0, 24.0).a() > 5);
        // and falls only on what is there
        let none = shadow(&[(ball(60.0, 0.0, 0.0, 15.0), 2.0, 2.0)], clip(), &|_| false).unwrap();
        assert!(none.0.pixels().iter().all(|c| c.a() == 0));
    }

    #[test]
    fn nothing_in_view_is_no_picture() {
        assert!(picture(&[ball(500.0, 500.0, 0.0, 10.0)], &[], 1.0, 1.0).is_none());
        assert!(picture(&[], &[], 1.0, 1.0).is_none());
        assert!(shadow(&[], clip(), &|_| true).is_none());
    }
}
