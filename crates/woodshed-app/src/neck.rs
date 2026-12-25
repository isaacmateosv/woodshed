//! The neck on screen: the board and its strings, which ring, bend and slide the way the part is
//! played; the fretting hand over them; and on top, always readable, the notes.

use crate::camera::{Camera, Neck, V3, add, mul};
use crate::draw::{ACCENT, BONE, WARN};
use crate::glove::{self, Blob, Bone, Stance, Target};
use crate::hand::Hand;
use crate::motion::{Attack, STRUM_STEP, StringMotion};
use crate::theme;
use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::hash::{Hash, Hasher};
use woodshed_core::fretboard::{is_bass, string_labels};
use woodshed_core::types::Tuning;

const WOOD: Color32 = Color32::from_rgb(0x3d, 0x24, 0x16);
const WOOD_SIDE: Color32 = Color32::from_rgb(0x5b, 0x3a, 0x24);
const FRET: Color32 = Color32::from_rgb(0xb8, 0xab, 0x9b);
const STRING: Color32 = Color32::from_rgb(0xdd, 0xd2, 0xc2);
/// The finger numbers on the hand.
const INK: Color32 = Color32::from_rgb(0x4a, 0x33, 0x29);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DotKind {
    Play,
    Root,
    /// the rest of the scale, not in the phrase
    Ghost,
    GhostRoot,
}

impl DotKind {
    fn ghost(self) -> bool {
        matches!(self, DotKind::Ghost | DotKind::GhostRoot)
    }
}

pub struct Dot {
    pub s: usize,
    pub f: i32,
    /// where in the fret it is, if not in the usual place just behind the wire (in frets)
    pub aside: f64,
    pub label: String,
    pub kind: DotKind,
    pub active: bool,
}

/// What the neck shows beyond the dots: strings in motion, and strings not to play.
#[derive(Default)]
pub struct Extra {
    pub motion: Vec<StringMotion>,
    pub muted: Vec<usize>,
    /// the fretting hand, drawn over the neck
    pub hand: Option<Hand>,
    /// how solid the hand is (0..1)
    pub solid: f32,
    /// the number of each finger at work, on the finger
    pub numbers: bool,
}

/// Which stretch of the neck to show, how it is drawn, and how tall the picture may be.
#[derive(Clone, Copy)]
pub struct Look {
    pub lo: i32,
    pub hi: i32,
    /// the frets the hand is on, or about to go to: when the whole stretch is too long to be shown
    /// at a readable size, the picture follows these
    pub now: (i32, i32),
    pub view: View,
    /// mirrored for a left-handed player
    pub lefty: bool,
    pub height: f32,
}

/// Which way the neck is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum View {
    /// Flat, nut on the left, low string at the bottom: the tab's layout.
    Across,
    /// Standing up, nut at the top, low string on the left: a guitar held up in front of you,
    /// and the layout of every chord chart.
    Upright,
    /// In perspective, as you see the neck looking down at your own guitar.
    Player,
}

impl View {
    pub fn id(self) -> &'static str {
        match self {
            View::Across => "across",
            View::Upright => "upright",
            View::Player => "player",
        }
    }
    pub fn from_id(id: &str) -> Option<View> {
        [View::Across, View::Upright, View::Player].into_iter().find(|v| v.id() == id)
    }
    pub fn next(self) -> View {
        match self {
            View::Across => View::Upright,
            View::Upright => View::Player,
            View::Player => View::Across,
        }
    }
}

// ---------------------------------------------------------------- where things are

/// The last fret there is.
const LAST: i32 = 24;
/// The strings keep this share of the board's width from its edges.
const EDGE: f32 = 0.09;
/// Room at the top of the picture for the buttons that lie over it.
pub const BAR: f32 = 50.0;
/// The side of the neck that shows in the player's view: how deep it is (mm), and how much it
/// draws in for every millimetre on the way down.
const SIDE_DEPTH: f64 = 14.0;
const SIDE_SLOPE: f64 = 0.2;
/// The least height for the neck with the hand on it.
pub const LOWEST: f32 = 250.0;
/// Room for the string names, and for the fret numbers.
const SIDE: f32 = 38.0;
const FOOT: f32 = 28.0;

/// Where fret `k` is along a string (fractional between frets): 0 = nut, 1 = bridge.
fn fret_pos(k: f64) -> f64 {
    1.0 - 2f64.powf(-k / 12.0)
}

/// Where a finger stops the string at fret `f` (fractional while sliding), just behind the fret.
/// An open string's mark lies beyond the nut.
fn finger_pos(f: f64) -> f64 {
    if f < 0.5 { -0.026 } else { fret_pos(f - 1.0) + 0.62 * (fret_pos(f) - fret_pos(f - 1.0)) }
}

/// The stretch of string from before fret `a` to fret `b`, with the open strings if it starts at
/// the nut.
fn stretch(a: i32, b: i32) -> (f64, f64) {
    (fret_pos(a as f64 - 1.0) - if a <= 1 { 0.045 } else { 0.012 }, fret_pos(b as f64) + 0.006)
}

/// The places of the board on screen. A place is given by `x` along the strings, as a share of
/// their length, and `v` across them: 0 = the bass edge of the board, 1 = the treble edge.
struct Board {
    player: bool,
    strings: usize,
    /// the stretch on show
    from: f64,
    to: f64,
    dims: Neck,
    /// the flat views: the bass corner at `from`, the way to `to`, and the way to the treble edge
    corner: Pos2,
    long: Vec2,
    wide: Vec2,
    cam: Camera,
}

impl Board {
    /// The stretch `from..to` in `area` of the picture `r`. The flat views fill the area, the
    /// player's view fits into it.
    fn new(view: View, strings: usize, bass: bool, lefty: bool, (from, to): (f64, f64), area: Rect, r: Rect) -> Board {
        let (corner, long, wide) = match view {
            View::Upright => (area.left_top(), vec2(0.0, area.height()), vec2(area.width(), 0.0)),
            _ => (area.left_bottom(), vec2(area.width(), 0.0), vec2(0.0, -area.height())),
        };
        // left-handed, everything is the mirror image, like the instrument itself
        let flip = |p: Pos2| if lefty { pos2(r.left() + r.right() - p.x, p.y) } else { p };
        let turn = |v: Vec2| if lefty { vec2(-v.x, v.y) } else { v };
        let dims = Neck::of(strings, bass);
        let frame = if lefty { Rect::from_two_pos(flip(area.left_top()), flip(area.right_bottom())) } else { area };
        let cam = Camera::new(&dims, from * dims.scale, to * dims.scale, frame, lefty);
        Board { player: view == View::Player, strings, from, to, dims, corner: flip(corner), long: turn(long), wide: turn(wide), cam }
    }

    fn at(&self, x: f64, v: f32) -> Pos2 {
        if self.player {
            self.above(x, v, 0.0)
        } else {
            self.corner + self.long * ((x - self.from) / (self.to - self.from)) as f32 + self.wide * v
        }
    }

    /// A place `z` mm above the board, in the player's view.
    fn above(&self, x: f64, v: f32, z: f64) -> Pos2 {
        let x = x * self.dims.scale;
        self.cam.place([x, (v as f64 - 0.5) * self.dims.width(x), z]).0
    }

    /// Where string `s` lies across the board; between and beyond the strings when fractional.
    fn string(&self, s: f64) -> f32 {
        EDGE + (s / (self.strings.max(2) - 1) as f64) as f32 * (1.0 - 2.0 * EDGE)
    }

    /// Directions on screen: along the strings toward the bridge, and across them from the low
    /// string to the high one. Text and arrows use these, so they follow any orientation.
    fn along(&self, x: f64, v: f32) -> Vec2 {
        (self.at(x + 0.002, v) - self.at(x, v)).normalized()
    }
    fn across(&self, x: f64, v: f32) -> Vec2 {
        (self.at(x, v + 0.01) - self.at(x, v)).normalized()
    }

    /// From one string to the next, in points, where a place is.
    fn gap(&self, x: f64, v: f32) -> f32 {
        let step = (1.0 - 2.0 * EDGE) / (self.strings.max(2) - 1) as f32;
        (self.at(x, v + 0.02) - self.at(x, v - 0.02)).length() / 0.04 * step
    }

    /// The place of a string's name, beside the end of the board.
    fn name(&self, v: f32) -> Pos2 {
        self.at(self.from, v) - self.along(self.from, v) * 15.0
    }

    /// The neck as something that hides what is behind it: how high it is at a point of the
    /// picture and how much of the point it covers, for [`glove::paint`]. `near` is the scale of
    /// the heights, in points to a millimetre.
    fn front(&self, p: Pos2, near: f64) -> (f32, f32) {
        if !self.player {
            return (0.0, 0.0);
        }
        let (q, dir, depth) = self.cam.look(p);
        let x = q[0] / self.dims.scale;
        if x < self.from || x > self.to {
            return (0.0, 0.0);
        }
        let half = self.dims.width(q[0]) / 2.0;
        // a millimetre across the board, seen from up here (points)
        let k = 0.8 * near;
        if q[1] >= -half {
            return ((-depth * near) as f32, ((half - q[1]) * k + 0.5).clamp(0.0, 1.0) as f32);
        }
        // past the near edge the look goes down the side of the neck
        let on = (-half - q[1]) / (dir[1] + SIDE_SLOPE * dir[2]);
        ((-(depth + on) * near) as f32, ((SIDE_DEPTH + on * dir[2]) * k + 0.5).clamp(0.0, 1.0) as f32)
    }

    fn shows(&self, x: f64) -> bool {
        x > self.from && x < self.to
    }
    /// Whether a note or a number there is on the board, not half over its end.
    fn fits(&self, x: f64) -> bool {
        let edge = 8.0 * (self.to - self.from) / self.long.length() as f64;
        x > self.from + edge && x < self.to - edge
    }

    fn outline(&self) -> [Pos2; 4] {
        [self.at(self.from, 0.0), self.at(self.to, 0.0), self.at(self.to, 1.0), self.at(self.from, 1.0)]
    }
}

/// How the picture is divided up: its height, and where in it the board goes. With the hand there
/// is room for it beyond the highest string.
fn plan(view: View, strings: usize, hand: bool, w: f32, height: f32) -> (f32, Rect) {
    match view {
        View::Across => {
            let (lo, hi) = (138.0, 240.0);
            let (h, board) = if hand {
                let h = height.clamp(LOWEST, 500.0);
                (h, ((h - FOOT) * 0.52).clamp(lo, hi))
            } else {
                let board = (height - FOOT - BAR - 8.0).clamp(lo, hi);
                (board + FOOT + BAR + 8.0, board)
            };
            (h, Rect::from_min_max(pos2(SIDE, h - FOOT - board), pos2(w, h - FOOT)))
        }
        View::Upright => {
            let h = height.clamp(300.0, 760.0);
            let gap = if strings > 5 { 26.0 } else { 32.0 };
            let board = gap * (strings.max(2) - 1) as f32 / (1.0 - 2.0 * EDGE);
            // the hand reaches in from the right
            let mid = if hand { (0.44 * w).min(w / 2.0 - 10.0) } else { 0.5 * w };
            (h, Rect::from_min_max(pos2(mid - board / 2.0, BAR + 18.0), pos2(mid + board / 2.0, h)))
        }
        View::Player => {
            let h = if hand { height.clamp(LOWEST, 540.0) } else { height.clamp(250.0, (0.3 * w + BAR + 40.0).max(250.0)) };
            // above it the knuckles, below it the thumb
            let (top, foot) = if hand { ((0.39 * h).max(BAR), 0.2 * h) } else { (BAR + 8.0, 40.0) };
            (h, Rect::from_min_max(pos2(SIDE, top), pos2(w - 16.0, h - foot)))
        }
    }
}

/// The frets to show: all of the stretch asked for, and more where there is room, so that the neck
/// keeps about its true proportions. Of a stretch too long for that, the part around the hand.
/// `before` is what was shown last: it stays as long as it will do.
fn window(look: &Look, strings: usize, bass: bool, area: Rect, before: Option<(i32, i32)>) -> (i32, i32) {
    let dims = Neck::of(strings, bass);
    // how much further apart the frets are than on a neck this wide, and the narrowest one (points)
    let size = |(a, b): (i32, i32)| {
        let (from, to) = stretch(a, b);
        let last = (fret_pos(b as f64) - fret_pos(b as f64 - 1.0)) / (to - from);
        if look.view == View::Player {
            let r = Rect::from_points(&Board::new(look.view, strings, bass, false, (from, to), area, area).outline());
            // it is as tall as fits, or as wide as fits
            ((area.width() / r.width()) as f64 * (r.height() / area.height()) as f64, last * r.width() as f64)
        } else {
            let (long, wide) = if look.view == View::Upright { (area.height(), area.width()) } else { (area.width(), area.height()) };
            let true_to = wide as f64 / dims.width((from + to) / 2.0 * dims.scale);
            (long as f64 / ((to - from) * dims.scale) / true_to, last * long as f64)
        }
    };
    let most = if look.view == View::Player { 1.04 } else { 1.25 };
    let least = match look.view {
        View::Across => 0.6,
        View::Upright => 0.38,
        View::Player => 0.72,
    };
    let tidy = |(a, b): (i32, i32)| {
        let a = a.clamp(1, LAST - 3);
        (a, b.clamp(a + 3, LAST))
    };
    let all = tidy((look.lo, look.hi));
    let (zoom, narrow) = size(all);
    let whole = zoom >= least && narrow >= 22.0;
    let need = if whole { all } else { tidy((look.now.0 - 1, look.now.1 + 1)) };
    let (mut a, mut b) = need;
    let mut up = true;
    while size((a, b)).0 > if whole { most } else { most.min(1.0) } && (a > 1 || b < LAST) {
        // on either side in turn, but first where the stretch goes on
        let (left, right) = (a > 1, b < LAST);
        let more = (left && a > all.0, right && b < all.1);
        if if more.0 != more.1 { more.1 } else { right && (up || !left) } {
            b += 1
        } else {
            a -= 1
        }
        up = !up;
    }
    match before {
        Some((c, d)) if c <= need.0 && need.1 <= d && d - c <= b - a + 2 => (c, d),
        _ => (a, b),
    }
}

/// How the neck was last shown, so that it stays put as long as what is played fits in it.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    size: (i32, i32),
    frets: (i32, i32),
}

// ---------------------------------------------------------------- pictures

/// A picture the app paints itself, kept until what it shows changes: quickly while it moves, and
/// once it has come to rest again at twice the resolution.
#[derive(Clone)]
struct Shot {
    key: u64,
    still: u8,
    sharp: bool,
    /// pixels to a point while it moves: what this computer keeps up with
    pace: f32,
    shown: Option<(egui::TextureHandle, Rect)>,
}

/// Frames without a change before a picture is painted again, sharper.
const REST: u8 = 5;
/// How long a moving picture may take (ms): a good part of a frame is left for everything else.
const TAKES: std::ops::Range<f32> = 3.0..8.0;

/// The next `pace` after a picture that took `ms`.
fn pace_after(pace: f32, ms: f32, most: f32) -> f32 {
    let next = if ms > TAKES.end {
        0.8 * pace
    } else if ms < TAKES.start {
        1.2 * pace
    } else {
        pace
    };
    next.clamp(0.5, most)
}

fn shot(ui: &Ui, name: &str, key: u64, soft: bool, paint: impl Fn(f32) -> Option<(ColorImage, Rect)>) -> Shape {
    let id = ui.scope_id().with(name);
    let ppp = ui.ctx().pixels_per_point();
    let mut s: Shot = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(Shot { key: 0, still: 0, sharp: false, pace: 1.0, shown: None });
    let same = s.key == key;
    s.still = if same { s.still.saturating_add(1) } else { 0 };
    let sharpen = !soft && !s.sharp && s.still >= REST;
    if !same || sharpen {
        let old = s.shown.take().map(|t| t.0);
        let start = std::time::Instant::now();
        s.shown = paint(if sharpen { ppp.max(2.0) } else { s.pace }).map(|(img, r)| {
            let look = egui::TextureOptions::LINEAR;
            let tex = match old {
                Some(mut t) => {
                    t.set(img, look);
                    t
                }
                None => ui.ctx().load_texture(name, img, look),
            };
            (tex, r)
        });
        if !sharpen {
            s.pace = pace_after(s.pace, start.elapsed().as_secs_f32() * 1000.0, ppp.max(1.0));
        }
        (s.key, s.sharp) = (key, sharpen);
    }
    if !s.sharp && !soft {
        ui.ctx().request_repaint();
    }
    let shape = s
        .shown
        .as_ref()
        .map_or(Shape::Noop, |(tex, r)| Shape::image(tex.id(), *r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE));
    ui.ctx().data_mut(|d| d.insert_temp(id, s));
    shape
}

/// The same number for the same picture, to an eighth of a point.
fn key_of(blobs: &mut dyn Iterator<Item = &Blob>, clip: Rect, solid: f32) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    let mut put = |v: f32| ((v * 8.0).round() as i32).hash(&mut h);
    for b in blobs {
        [b.a.x, b.a.y, b.b.x, b.b.y, b.za, b.zb, b.ra, b.rb].into_iter().for_each(&mut put);
    }
    [clip.left(), clip.top(), clip.right(), clip.bottom(), solid * 100.0].into_iter().for_each(&mut put);
    // never the number of a picture not painted yet
    h.finish() | 1
}

// ---------------------------------------------------------------- the picture of the neck

/// Draws the neck over the full width of `ui` and returns its place. Buttons may lie over the top
/// [`BAR`] points of it.
pub fn show(ui: &mut Ui, tuning: &Tuning, dots: &[Dot], look: &Look, extra: &Extra) -> Rect {
    let (strings, bass) = (tuning.strings.len(), is_bass(tuning));
    let w = ui.available_width().max(320.0);
    let (h, area) = plan(look.view, strings, extra.hand.is_some(), w, look.height);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let area = area.translate(r.min.to_vec2());
    let p = ui.painter_at(r);

    // which frets: the same as before while the notes are among them, else the neck glides along
    let id = ui.scope_id().with((look.view, strings, bass));
    let size = (w.round() as i32, h.round() as i32);
    let before: Option<Shown> = ui.ctx().data(|d| d.get_temp(id));
    let frets = window(look, strings, bass, area, before.filter(|s| s.size == size).map(|s| s.frets));
    ui.ctx().data_mut(|d| d.insert_temp(id, Shown { size, frets }));
    let (from, to) = stretch(frets.0, frets.1);
    let glide = |end: &str, v: f64| ui.ctx().animate_value_with_time(id.with(end), v as f32 * 1000.0, 0.22) as f64 / 1000.0;
    let board = Board::new(look.view, strings, bass, look.lefty, (glide("from", from), glide("to", to)), area, r);

    let faint = theme::TEXT3;
    wood(&p, &board);
    for (i, l) in string_labels(tuning).iter().enumerate() {
        let c = board.name(board.string((strings - 1 - i) as f64));
        p.text(c, Align2::CENTER_CENTER, l, FontId::proportional(12.5), faint);
    }
    for k in 1..=LAST {
        let x = finger_pos(k as f64);
        if board.fits(x) {
            // in the player's view they are on the side of the neck, like a guitar's side markers
            let (c, col) = if board.player {
                (board.above(x, 0.03, -7.0), BONE.gamma_multiply(0.8))
            } else {
                (board.at(x, 0.0) - board.across(x, 0.0) * 15.0, faint)
            };
            p.text(c, Align2::CENTER_CENTER, k.to_string(), FontId::proportional(12.5), col);
        }
    }
    for s in 0..strings {
        string(&p, &board, s, extra);
    }
    for &s in extra.muted.iter().filter(|&&s| s < strings) {
        // in the open-string column, where an open string's marker would be: "don't play this one".
        // up the neck there is no open-string column: at the board's near edge
        let x = if board.from < -0.03 { finger_pos(0.0) } else { board.from + 0.01 };
        let c = board.at(x, board.string(s as f64));
        for d in [vec2(6.0, 6.0), vec2(6.0, -6.0)] {
            p.line_segment([c - d, c + d], Stroke::new(2.2, WARN));
        }
    }
    // the hand lies over the rest of the scale, and under the notes
    notes(&p, &board, dots.iter().filter(|d| d.kind.ghost()), extra);
    if let Some(h) = &extra.hand {
        let shown = dots.iter().filter(|d| !d.kind.ghost() && board.fits(finger_pos(d.f as f64)));
        let taken: Vec<Pos2> = shown.map(|d| board.at(finger_pos(d.f as f64 + d.aside), board.string(d.s as f64))).collect();
        hand(ui, &p, &board, h, extra, &taken, r);
    }
    strum(&p, &board, extra);
    notes(&p, &board, dots.iter().filter(|d| !d.kind.ghost()), extra);
    r
}

/// The board, its inlays and its frets; in the player's view also the side of the neck you see
/// from above.
fn wood(p: &Painter, b: &Board) {
    let [near, far, ..] = b.outline();
    if b.player {
        let low = |x: f64| b.above(x, (SIDE_DEPTH * SIDE_SLOPE / b.dims.width(x * b.dims.scale)) as f32, -SIDE_DEPTH);
        p.add(Shape::convex_polygon(vec![near, far, low(b.to), low(b.from)], WOOD_SIDE, Stroke::NONE));
    }
    p.add(Shape::convex_polygon(b.outline().to_vec(), WOOD, Stroke::NONE));
    for f in (1..=LAST).filter(|f| [3, 5, 7, 9, 0].contains(&(f % 12))) {
        let x = (fret_pos(f as f64 - 1.0) + fret_pos(f as f64)) / 2.0;
        if !b.shows(x) {
            continue;
        }
        let vs: &[f32] = if f % 12 == 0 { &[0.3, 0.7] } else { &[0.5] };
        for &v in vs {
            let k = 0.24 * b.gap(x, v);
            let size = if b.player { vec2(1.5 * k, 0.9 * k) } else { vec2(k, k) };
            p.add(Shape::ellipse_filled(b.at(x, v), size, Color32::from_rgba_unmultiplied(0xe9, 0xc8, 0x96, 70)));
        }
    }
    for k in 0..=LAST {
        let x = fret_pos(k as f64);
        if b.shows(x) || k > 0 && (x - b.to).abs() < 1e-6 {
            p.line_segment([b.at(x, 0.0), b.at(x, 1.0)], if k == 0 { Stroke::new(5.0, BONE) } else { Stroke::new(2.0, FRET) });
        }
    }
}

/// Sideways push of a bend at `x`, across the board: largest at the finger, nothing at the nut
/// and the bridge. Treble strings are pushed toward the bass side, bass strings pulled toward the
/// treble.
fn pushed(b: &Board, m: &StringMotion, x: f64) -> f32 {
    if m.bend <= 0.0 {
        return 0.0;
    }
    let xf = finger_pos(m.fret).clamp(0.01, 0.99);
    let share = if x < xf { x / xf } else { (1.0 - x) / (1.0 - xf) };
    let side = if m.s * 2 >= b.strings { -1.0 } else { 1.0 };
    // a whole-step bend moves the string most of the way to its neighbour
    side * (m.bend / 2.0).min(1.6) * 0.8 * (b.string(1.0) - b.string(0.0)) * share.clamp(0.0, 1.0) as f32
}

fn moving(extra: &Extra, s: usize) -> Option<&StringMotion> {
    extra.motion.iter().find(|m| m.s == s)
}

fn string(p: &Painter, b: &Board, s: usize, extra: &Extra) {
    // a seven-string's extra string is the thickest; the other six as on a six-string
    const WIDTHS: [f32; 6] = [2.2, 1.9, 1.6, 1.3, 1.05, 0.9];
    let extra_low = b.strings.saturating_sub(WIDTHS.len());
    let width = if s < extra_low { 2.5 } else { WIDTHS.get(s - extra_low).copied().unwrap_or(1.0) };
    let v = b.string(s as f64);
    let Some(m) = moving(extra, s).filter(|m| m.ring > 0.01 || m.bend > 0.01) else {
        p.line_segment([b.at(b.from, v), b.at(b.to, v)], Stroke::new(width, STRING));
        return;
    };
    // it vibrates between the fret that stops it and the bridge: a node at the fret, widest toward
    // the bridge end of what is in view
    let node = if m.fret < 0.5 { 0.0 } else { fret_pos(m.fret.round().max(1.0)) };
    let shape = |x: f64| if x <= node { 0.0 } else { (std::f64::consts::PI * (x - node) / (1.0 - node)).sin() };
    let top = shape(b.to.min(0.5 + node / 2.0)).max(1e-3);
    let spacing = b.string(1.0) - b.string(0.0);
    let amp = |x: f64| m.ring * 0.26 * spacing * (shape(x) / top).clamp(0.0, 1.0).sqrt() as f32;
    // the first instant of a pick or strum: the string is pulled aside before it rings
    let pull = match m.attack {
        Attack::Pick | Attack::Strum { .. } if m.since < 0.04 => {
            let dir = if matches!(m.attack, Attack::Strum { down: false }) { -1.0 } else { 1.0 };
            dir * (1.0 - (m.since / 0.04) as f32)
        }
        _ => 0.0,
    };
    let xs: Vec<f64> = (0..=64).map(|i| b.from + (b.to - b.from) * i as f64 / 64.0).collect();
    let mid = |x: f64| v + pushed(b, m, x);
    if pull == 0.0 && m.ring > 0.01 {
        // a ringing string is a blur, the way the eye sees it
        let blur = Color32::from_rgba_unmultiplied(0xef, 0xe3, 0xcd, (30.0 + 70.0 * m.ring.min(1.0)) as u8);
        let side = |x: f64, k: f32| b.at(x, mid(x) + k * amp(x));
        // from the nut to the finger it is still, and a shape without a width would draw as specks
        for x in xs.windows(2).filter(|x| (side(x[0], 1.0) - side(x[0], -1.0)).length() > 0.3) {
            p.add(Shape::convex_polygon(vec![side(x[0], -1.0), side(x[1], -1.0), side(x[1], 1.0), side(x[0], 1.0)], blur, Stroke::NONE));
        }
    }
    p.add(Shape::line(xs.iter().map(|&x| b.at(x, mid(x) + pull * amp(x))).collect(), Stroke::new(width + 0.4, STRING)));
}

/// The fretting hand, with its shadow under it and the number of each working finger on it, clear
/// of the notes, which are at `taken`.
fn hand(ui: &Ui, p: &Painter, b: &Board, h: &Hand, extra: &Extra, taken: &[Pos2], r: Rect) {
    let scale = b.dims.scale;
    let xc = finger_pos(h.index + 1.5);
    let nut = b.at(0.0, 0.5);
    let (ex, ey) = (b.along(0.0, 0.5), b.across(0.0, 0.5));
    // points to a millimetre. The flat views are not quite to scale; the hand follows the frets as
    // long as it does not look out of proportion to the strings
    let wide = (b.at(xc, 1.0) - b.at(xc, 0.0)).length() as f64;
    let m = if b.player {
        1.0
    } else {
        let (long, across) = (b.long.length() as f64 / ((b.to - b.from) * scale), wide / b.dims.width(xc * scale));
        long.clamp(0.78 * across, across)
    };
    let unit_x = |x: f64| if b.player { x * scale } else { (b.at(x, 0.5) - nut).dot(ex) as f64 / m };
    let unit_y = |x: f64, v: f32| (v - 0.5) as f64 * if b.player { b.dims.width(x * scale) } else { wide / m };
    let targets = h.fingers.map(|f| {
        let x = finger_pos(f.fret);
        // a finger goes with the string it bends, and lets go of it as it lifts
        let push = f.press * f.string.and_then(|s| moving(extra, s)).map_or(0.0, |m| pushed(b, m, x));
        Target { x: unit_x(x), y: unit_y(x, b.string(f.reach) + push), press: f.press as f64, flat: f.flat as f64 }
    });
    // high up the frets are narrower than the fingers: they squeeze together
    let fret = (unit_x(finger_pos(h.index + 3.0)) - unit_x(finger_pos(h.index))) / 3.0;
    let size = (fret / 19.0).clamp(0.8, 1.0);
    let spread = 19.0 * size + 0.12 * (fret - 19.0).clamp(0.0, 20.0);
    let stance = if b.player { Stance::Own } else { Stance::Shown };
    let body = glove::pose(&targets, stance, unit_y(xc, 1.0), size, spread, unit_x(fret_pos(18.0)));

    let near = b.cam.place([xc * scale, 0.0, 0.0]).1;
    let mid = unit_x(xc);
    let place = |q: V3| {
        if b.player {
            let (c, k) = b.cam.place(q);
            (c, k, -b.cam.depth(q) * near)
        } else {
            // seen from straight above, from an arm's length away
            let k = 420.0 / (420.0 - q[2]).max(120.0);
            let (x, y) = (mid + (q[0] - mid) * k, q[1] * k);
            (nut + (ex * x as f32 + ey * y as f32) * m as f32, m * k, q[2] * m)
        }
    };
    let skin = glove::skin(&body, size, &place);
    let outline = b.outline();

    // its shadow on the board, thrown away from the light, softer the higher the part above it
    let away = vec2(0.42, 0.58);
    let away: V3 = [away.dot(ex) as f64, away.dot(ey) as f64, 0.0];
    let fall = |q: V3, r: f64| {
        let z = (q[2] - 0.6 * r).max(0.0);
        let (c, k, _) = place(add([q[0], q[1], 0.0], mul(away, z)));
        (c, (0.92 * r * k) as f32, ((1.5 + 0.32 * z) * k) as f32)
    };
    let shade: Vec<(Blob, f32, f32)> = body
        .bones(size)
        .iter()
        .map(|&Bone { a, b, ra, rb }| {
            let ((a, ra, sa), (b, rb, sb)) = (fall(a, ra), fall(b, rb));
            (Blob { a, b, za: 0.0, zb: 0.0, ra, rb, back: [0.0; 2] }, sa, sb)
        })
        .collect();
    let over = Rect::from_points(&outline).intersect(r);
    let key = key_of(&mut shade.iter().map(|s| &s.0), over, 0.0);
    p.add(shot(ui, "shade", key, true, |_| glove::shadow(&shade, over, &|q| !b.player || inside(&outline, q))));

    let key = key_of(&mut skin.palm.iter().chain(skin.fingers.iter().flatten()), r, extra.solid);
    p.add(shot(ui, "hand", key, false, |s| glove::paint(&skin, &|q| b.front(q, near), r, s, extra.solid)));
    // which finger it is, on its middle bone; further back if a note or another finger lies over
    // that
    for (k, f) in h.fingers.iter().enumerate().filter(|(_, f)| extra.numbers && f.press > 0.5) {
        let j = &body.fingers[k];
        let on = |a: V3, b: V3, u: f64| place(add(mul(a, 1.0 - u), mul(b, u)));
        let mut spots =
            [on(j[1], j[2], 0.4), on(j[1], j[2], 0.1), on(j[1], j[0], 0.2), on(j[1], j[0], 0.4), on(j[1], j[0], 0.6), on(j[1], j[0], 0.8)];
        if f.flat > 0.5 {
            spots.rotate_left(3);
        }
        // in the picture, and not under the buttons over its top
        let open = Rect::from_min_max(pos2(r.left(), r.top() + BAR - 8.0), r.max).shrink(8.0);
        let free = |c: Pos2| open.contains(c) && taken.iter().all(|t| t.distance(c) > 21.0);
        if let Some((c, s, _)) = spots.into_iter().find(|&(c, _, z)| free(c) && !skin.covered(k, c, z as f32)) {
            p.text(
                c,
                Align2::CENTER_CENTER,
                (k + 1).to_string(),
                FontId::new((9.5 * size * s).clamp(12.0, 20.0) as f32, theme::semibold()),
                INK,
            );
        }
    }
}

/// Whether a point lies in a convex shape.
fn inside(q: &[Pos2; 4], p: Pos2) -> bool {
    let side = |i: usize| {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
    };
    (0..4).all(|i| side(i) >= 0.0) || (0..4).all(|i| side(i) <= 0.0)
}

/// A strum: the pick crossing the strings, and which way it goes.
fn strum(p: &Painter, b: &Board, extra: &Extra) {
    let strums = extra.motion.iter().filter_map(|m| if let Attack::Strum { down } = m.attack { Some((down, m.since)) } else { None });
    let Some((down, since)) = strums.min_by(|x, y| x.1.total_cmp(&y.1)).filter(|s| s.1 < 0.45) else { return };
    let sweep = (since / (STRUM_STEP * extra.motion.len().max(1) as f64 + 0.02)).clamp(0.0, 1.0) as f32;
    let (start, end) = if down { (-0.04, 1.04) } else { (1.04, -0.04) };
    let v = start + (end - start) * sweep;
    let fade = (1.0 - (since / 0.45) as f32).clamp(0.0, 1.0);
    let x = b.to - 0.1 * (b.to - b.from);
    let c = b.at(x, v);
    // the pick points the way it travels: a down-stroke goes from the low string to the high
    let dir = if down { b.across(x, v) } else { -b.across(x, v) };
    let side = dir.rot90();
    p.add(Shape::convex_polygon(
        vec![c - dir * 6.0 - side * 7.0, c + dir * 9.0, c - dir * 6.0 + side * 7.0],
        ACCENT.gamma_multiply(fade),
        Stroke::new(1.0, BONE.gamma_multiply(fade)),
    ));
    let word = if down { "↓ down" } else { "↑ up" };
    p.text(c - dir * 24.0, Align2::CENTER_CENTER, word, FontId::proportional(13.0), BONE.gamma_multiply(fade));
}

/// The notes. The one being played follows its string: along a slide, sideways in a bend.
fn notes<'a>(p: &Painter, b: &Board, dots: impl Iterator<Item = &'a Dot>, extra: &Extra) {
    let (mut order, out): (Vec<&Dot>, Vec<&Dot>) = dots.partition(|d| b.fits(finger_pos(d.f as f64)));
    for d in out.into_iter().filter(|d| !d.kind.ghost()) {
        beyond(p, b, d);
    }
    // far ones first, so nearer ones lie over them
    order.sort_by_key(|d| (d.active, std::cmp::Reverse(if b.player { d.s } else { 0 })));
    let mut names = Vec::new();
    for d in order {
        let m = if d.active { moving(extra, d.s) } else { None };
        let (x, v) = match m {
            Some(m) => (finger_pos(m.fret), b.string(d.s as f64) + pushed(b, m, finger_pos(m.fret))),
            None => (finger_pos(d.f as f64 + d.aside), b.string(d.s as f64)),
        };
        let c = b.at(x, v);
        // the notes of two strings must not run together
        let mut rad = if b.player { (0.62 * b.gap(x, v)).clamp(8.0, 14.0) } else { (0.43 * b.gap(x, v)).clamp(9.5, 14.0) };
        if let Some(m) = m {
            match m.attack {
                // a hammer-on lands: the finger comes down hard
                Attack::Hammer if m.since < 0.12 => rad *= 1.0 + 0.35 * (1.0 - (m.since / 0.12) as f32),
                // a tap: the picking hand's finger strikes the string, a ring spreads from it
                Attack::Tap if m.since < 0.3 => {
                    let f = (m.since / 0.3) as f32;
                    p.circle_stroke(c, rad * (1.2 + 1.6 * f), Stroke::new(2.0, ACCENT.gamma_multiply(1.0 - f)));
                }
                // a pull-off: the finger flicks off sideways
                Attack::Pull if m.since < 0.12 => {
                    let f = 1.0 - (m.since / 0.12) as f32;
                    p.circle_stroke(c - b.across(x, v) * (6.0 * f), rad * 0.9, Stroke::new(1.5, BONE.gamma_multiply(f)));
                }
                _ => {}
            }
            if let Some(l) = &m.label {
                // on the bass side of the dot: the hand comes from the other
                let g = p.layout_no_wrap(l.clone(), FontId::proportional(12.5), BONE);
                let size = g.size() + vec2(8.0, 2.0);
                let to = -b.across(x, v);
                let off =
                    if to.x.abs() > to.y.abs() { vec2(to.x.signum() * (rad + 4.0 + size.x / 2.0), 0.0) } else { vec2(0.0, rad + 11.0) };
                names.push((Rect::from_center_size(c + off, size), g));
            }
        }
        let flat = if b.player { 0.74 } else { 1.0 };
        let dark = Color32::from_rgb(0x2b, 0x17, 0x0e);
        let (fill, line, ink) = match (d.kind, d.active) {
            (_, true) => (ACCENT, Stroke::new(2.0, BONE), Color32::WHITE),
            (DotKind::Root, _) => (BONE, Stroke::new(1.5, dark), dark),
            (DotKind::Play, _) => (Color32::from_rgb(0x18, 0x10, 0x0c), Stroke::new(1.5, BONE), BONE),
            (DotKind::GhostRoot, _) => (Color32::TRANSPARENT, Stroke::new(1.6, BONE.gamma_multiply(0.8)), BONE.gamma_multiply(0.85)),
            (DotKind::Ghost, _) => (Color32::TRANSPARENT, Stroke::new(1.2, BONE.gamma_multiply(0.55)), BONE.gamma_multiply(0.7)),
        };
        let root = matches!(d.kind, DotKind::Root | DotKind::GhostRoot);
        let size = vec2(rad, rad * flat);
        if root {
            p.rect(Rect::from_center_size(c, 2.0 * size), CornerRadius::same((rad * 0.4) as u8), fill, line, StrokeKind::Middle);
        } else {
            p.add(Shape::Ellipse(egui::epaint::EllipseShape { center: c, radius: size, fill, stroke: line, angle: 0.0 }));
        }
        if !d.label.is_empty() {
            p.text(c, Align2::CENTER_CENTER, &d.label, FontId::proportional(rad.max(9.5)), ink);
        }
    }
    // technique names on top of everything
    for (bg, g) in names {
        p.rect_filled(bg, 3.0, Color32::from_black_alpha(190));
        p.galley(bg.center() - g.size() / 2.0, g, BONE);
    }
}

/// A note outside the stretch on show: an open string sounds at its name; a note further up or
/// down the neck, such as one the picking hand taps, is pointed at from the edge while it sounds.
fn beyond(p: &Painter, b: &Board, d: &Dot) {
    let v = b.string(d.s as f64);
    if d.f == 0 {
        let (fill, line) =
            if d.active { (ACCENT, Stroke::NONE) } else { (Color32::TRANSPARENT, Stroke::new(1.3, BONE.gamma_multiply(0.7))) };
        p.circle(b.name(v), 9.5, fill, line);
        if d.active {
            p.text(b.name(v), Align2::CENTER_CENTER, "0", FontId::new(12.0, theme::semibold()), Color32::WHITE);
        }
        return;
    }
    if !d.active {
        return;
    }
    let up = finger_pos(d.f as f64) >= b.to;
    let (x, to) = if up { (b.to, 1.0) } else { (b.from.max(0.0), -1.0) };
    let to = b.along(x, v) * to;
    let c = b.at(x, v) - to * 24.0;
    p.rect(Rect::from_center_size(c, vec2(26.0, 18.0)), 5.0, ACCENT, Stroke::new(1.5, BONE), StrokeKind::Middle);
    p.text(c, Align2::CENTER_CENTER, d.f.to_string(), FontId::new(12.5, theme::semibold()), Color32::WHITE);
    let (tip, side) = (c + to * 22.0, to.rot90() * 5.0);
    p.add(Shape::convex_polygon(vec![tip, tip - to * 6.0 + side, tip - to * 6.0 - side], ACCENT, Stroke::NONE));
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWS: [View; 3] = [View::Across, View::Upright, View::Player];

    fn look(lo: i32, hi: i32, view: View) -> Look {
        Look { lo, hi, now: (lo, lo + 3), view, lefty: false, height: 330.0 }
    }

    fn board(view: View, lefty: bool, frets: (i32, i32)) -> (Board, Rect) {
        let (h, area) = plan(view, 6, true, 900.0, 330.0);
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(900.0, h));
        (Board::new(view, 6, false, lefty, stretch(frets.0, frets.1), area.translate(r.min.to_vec2()), r), r)
    }

    #[test]
    fn every_view_round_trips_through_its_saved_name() {
        for v in VIEWS {
            assert_eq!(View::from_id(v.id()), Some(v));
        }
        assert_eq!(View::from_id("sideways"), None);
        // V walks through all three and comes back
        assert_eq!(View::Across.next().next().next(), View::Across);
    }

    #[test]
    fn each_view_puts_the_nut_and_the_strings_where_they_belong() {
        let ends = |v| {
            let (b, _) = board(v, false, (1, 5));
            (b.at(0.0, b.string(0.0)), b.at(0.2, b.string(0.0)), b.at(0.0, b.string(5.0)))
        };
        let (nut, far, high) = ends(View::Upright);
        assert!(nut.y < far.y && nut.x < high.x, "a chord chart: nut on top, low string on the left");
        for v in [View::Across, View::Player] {
            let (nut, far, high) = ends(v);
            assert!(nut.x < far.x && nut.y > high.y, "{v:?}: nut on the left, low string at the bottom, like the tab");
        }
    }

    #[test]
    fn left_handed_mirrors_every_view_and_nothing_else() {
        for v in VIEWS {
            let ((a, r), (b, _)) = (board(v, false, (3, 8)), board(v, true, (3, 8)));
            for (x, s) in [(0.2, 0.0), (0.25, 5.0), (0.33, 2.0)] {
                let (p, q) = (a.at(x, a.string(s)), b.at(x, b.string(s)));
                assert!((p.y - q.y).abs() < 1e-2, "{v:?}: heights stay");
                assert!((p.x + q.x - r.left() - r.right()).abs() < 1e-2, "{v:?}: mirrored about the middle: {p:?} {q:?}");
            }
        }
    }

    #[test]
    fn the_whole_phrase_is_in_view_if_it_can_be_read_and_else_the_hand() {
        for v in VIEWS {
            for (w, height) in [(460.0, 290.0), (900.0, 345.0), (1500.0, 520.0)] {
                let (_, area) = plan(v, 6, true, w, height);
                for (lo, hi) in [(1, 2), (1, 5), (5, 9), (12, 17), (4, 17), (1, 24), (20, 24)] {
                    for hand in lo..=(hi - 3).max(lo) {
                        let look = Look { now: (hand, hand + 3), ..look(lo, hi, v) };
                        let (a, b) = window(&look, 6, false, area, None);
                        assert!(a >= 1 && b <= LAST && b >= a + 3);
                        assert!(a <= hand && (hand + 3).min(LAST) <= b, "{v:?} {w}: the hand at {hand} in {a}..{b}");
                        let whole = a <= lo && hi <= b;
                        assert!(whole || hi - lo > 4, "{v:?} {w}: {lo}..{hi} in {a}..{b}");
                        if v != View::Player {
                            // the frets are never so close that the notes on them touch
                            let (from, to) = stretch(a, b);
                            let long = if v == View::Upright { area.height() } else { area.width() } as f64;
                            let last = (fret_pos(b as f64) - fret_pos(b as f64 - 1.0)) / (to - from) * long;
                            assert!(last > 17.0, "{v:?} {w}: {lo}..{hi} at {hand}: {last:.0} points in {a}..{b}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_neck_stays_put_while_it_can() {
        let (_, area) = plan(View::Across, 6, true, 900.0, 345.0);
        let first = window(&look(5, 9, View::Across), 6, false, area, None);
        // the next phrase is among the frets on show: nothing moves
        assert_eq!(window(&look(first.0 + 1, first.0 + 4, View::Across), 6, false, area, Some(first)), first);
        // it is not: the neck moves to it
        let far = window(&look(first.1 + 1, first.1 + 4, View::Across), 6, false, area, Some(first));
        assert!(far.0 <= first.1 + 1 && first.1 + 4 <= far.1);
        // and does not stay zoomed out after a phrase that covers a lot of it
        let next = window(&look(9, 12, View::Across), 6, false, area, Some((1, 24)));
        assert!(next.1 - next.0 < 14, "{next:?}");
    }

    #[test]
    fn the_neck_hides_only_what_is_behind_it() {
        let (b, _) = board(View::Player, false, (4, 11));
        let near = b.cam.place([200.0, 0.0, 0.0]).1;
        let at = |q: V3| {
            let (p, _) = b.cam.place(q);
            let (h, covers) = b.front(p, near);
            // hidden: it is lower than the neck where the neck is in the way
            covers > 0.5 && -b.cam.depth(q) * near < h as f64
        };
        assert!(!at([200.0, 0.0, 12.0]), "a finger over the board");
        assert!(!at([200.0, 45.0, 0.0]) && !at([200.0, -45.0, -8.0]), "beside the neck there is nothing in the way");
        assert!(at([200.0, 40.0, -45.0]), "the palm, behind the board");
        assert!(at([200.0, 0.0, -30.0]), "the thumb, behind the side of the neck");
        assert!(!at([200.0, -36.0, -4.0]), "its tip, over the near edge");
        // the flat views look straight down: nothing is in the way
        assert_eq!(board(View::Across, false, (4, 11)).0.front(pos2(400.0, 200.0), 1.0).1, 0.0);
    }

    #[test]
    fn a_moving_picture_settles_at_what_the_computer_can_paint_in_time() {
        for (full, most) in [(1.0, 1.0), (6.0, 1.0), (6.0, 2.0), (25.0, 2.0), (40.0, 1.0)] {
            // `full`: how long one takes at a pixel to a point
            let mut pace = 1.0;
            for _ in 0..30 {
                pace = pace_after(pace, full * pace * pace, most);
            }
            let settled = pace_after(pace, full * pace * pace, most);
            assert_eq!(pace, settled, "it comes to rest: no flicker between two sizes");
            assert!((0.5..=most).contains(&pace) && (full * pace * pace <= TAKES.end || pace == 0.5), "{full} ms: {pace}");
        }
    }

    #[test]
    fn the_board_stays_inside_its_picture() {
        for v in VIEWS {
            for hand in [true, false] {
                for (w, height) in [(460.0, 100.0), (900.0, 330.0), (1500.0, 900.0)] {
                    let (h, area) = plan(v, 6, hand, w, height);
                    let r = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
                    assert!(r.contains_rect(area), "{v:?} {w}x{height}: {area:?} in {r:?}");
                    assert!(area.top() >= BAR - 1.0, "{v:?} {w}x{height}: clear of the buttons");
                }
            }
        }
    }
}
