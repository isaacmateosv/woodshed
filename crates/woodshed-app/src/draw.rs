//! Pictures drawn from data: the tab, the neck (flat diagram or the player's-eye view) and the
//! chord chart cells. The same geometry as the web lab, painted with egui.
use crate::camera::{Camera, Neck, V3};
use crate::glove::{self, Target};
use crate::hand::Hand;
use crate::motion::{Attack, STRUM_STEP, StringMotion};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::collections::HashMap;
use woodshed_core::fretboard::{is_bass, string_labels};
use woodshed_core::score::Verdict;
use woodshed_core::types::{Articulation, Note, Tuning};

pub const ACCENT: Color32 = Color32::from_rgb(0xe0, 0x4a, 0x3f);
pub const WOOD: Color32 = Color32::from_rgb(0x3d, 0x24, 0x16);
pub const WOOD_SIDE: Color32 = Color32::from_rgb(0x5b, 0x3a, 0x24);
pub const BONE: Color32 = Color32::from_rgb(0xef, 0xe3, 0xcd);
pub const FRET: Color32 = Color32::from_rgb(0xb8, 0xab, 0x9b);
pub const GOOD: Color32 = Color32::from_rgb(0x3f, 0xa3, 0x5b);
pub const WARN: Color32 = Color32::from_rgb(0xd8, 0x9a, 0x2b);

pub fn verdict_color(v: Verdict) -> Color32 {
    match v {
        Verdict::Hit => GOOD,
        Verdict::Late | Verdict::Early | Verdict::Octave => WARN,
        Verdict::Wrong | Verdict::Missed => ACCENT,
    }
}

/// Tab for the notes `idx` of a phrase, time running left to right, highest string on top.
/// The playhead and per-note verdicts (after a scored take) are drawn on it.
pub fn tab(
    ui: &mut Ui,
    notes: &[Note],
    idx: &[usize],
    tuning: &Tuning,
    t0: f64,
    t1: f64,
    pos: Option<f64>,
    verdicts: &HashMap<usize, Verdict>,
) {
    let ns = tuning.strings.len();
    let row = 20.0;
    let w = ui.available_width().max(200.0);
    let h = row * (ns as f32 - 1.0) + 40.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let ink = vis.text_color();
    let faint = vis.weak_text_color();
    let x0 = rect.left() + 30.0;
    let x1 = rect.right() - 10.0;
    let span = (t1 - t0).max(0.2);
    let x_at = |t: f64| x0 + ((t - t0) / span) as f32 * (x1 - x0);
    let y_at = |s: usize| rect.top() + 14.0 + row * (ns - 1 - s) as f32;
    let labels = string_labels(tuning);
    for s in 0..ns {
        p.line_segment([pos2(x0, y_at(s)), pos2(x1, y_at(s))], Stroke::new(1.0, faint));
        p.text(
            pos2(rect.left() + 12.0, y_at(s)),
            Align2::CENTER_CENTER,
            labels.get(ns - 1 - s).map_or("", |l| l.as_str()),
            FontId::proportional(12.0),
            faint,
        );
    }
    let bg = vis.extreme_bg_color;
    for &i in idx {
        let n = &notes[i];
        let (Some(s), Some(f)) = (n.string, n.fret) else { continue };
        let (x, y) = (x_at(n.t), y_at(s));
        // the note's length, as a thin bar along the string
        p.line_segment([pos2(x, y), pos2(x_at(n.t + n.d).min(x1), y)], Stroke::new(3.0, faint.gamma_multiply(0.5)));
        let on = pos.is_some_and(|t| t >= n.t && t < n.t + n.d.max(0.08));
        let mut text = f.to_string();
        match n.art {
            Articulation::Hammer => text = format!("h{f}"),
            Articulation::Pull => text = format!("p{f}"),
            Articulation::Slide => text = format!("/{f}"),
            Articulation::Tap => text = format!("t{f}"),
            _ => {}
        }
        if let Some(b) = n.bend {
            text.push_str(if (b - 2.0).abs() < 0.3 { "b" } else { "b½" });
        }
        if n.vib.is_some() {
            text.push('~');
        }
        let galley = p.layout_no_wrap(text, FontId::proportional(14.0), ink);
        let r = Rect::from_center_size(pos2(x + galley.size().x / 2.0 - 4.0, y), galley.size() + vec2(6.0, 2.0));
        let fill = match verdicts.get(&i) {
            Some(v) => verdict_color(*v).gamma_multiply(0.55),
            None if on => ACCENT,
            None => bg,
        };
        p.rect_filled(r, CornerRadius::same(4), fill);
        p.galley(r.left_top() + vec2(3.0, 1.0), galley, ink);
    }
    if let Some(t) = pos.filter(|t| *t >= t0 && *t <= t1) {
        let x = x_at(t);
        p.line_segment([pos2(x, rect.top() + 4.0), pos2(x, y_at(0) + 10.0)], Stroke::new(2.0, ACCENT));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DotKind {
    Play,
    Root,
    Ghost,
    GhostRoot,
}

pub struct Dot {
    pub s: usize,
    pub f: i32,
    pub label: String,
    pub kind: DotKind,
    pub active: bool,
}

/// Where fret k sits along a string, as a share of the scale length.
fn fret_pos(k: i32) -> f64 {
    fret_posf(k as f64)
}

/// Position along the string of a (possibly fractional) fret: 0 = nut, 1 = bridge.
fn fret_posf(k: f64) -> f64 {
    1.0 - 2f64.powf(-k / 12.0)
}

/// Where a finger stops the string at fret `f` (fractional while sliding), just behind the fret.
fn finger_pos(f: f64) -> f64 {
    if f < 0.5 { fret_posf(0.0) - 0.026 } else { fret_posf(f - 1.0) + 0.62 * (fret_posf(f) - fret_posf(f - 1.0)) }
}

/// What the neck shows beyond the dots: strings in motion, and strings not to play.
#[derive(Default)]
pub struct NeckExtra {
    pub motion: Vec<StringMotion>,
    pub muted: Vec<usize>,
    /// the fretting hand, drawn over the neck
    pub hand: Option<Hand>,
}

/// The finger numbers on the hand.
const HAND_INK: Color32 = Color32::from_rgb(0x2a, 0x1c, 0x16);

/// Shows a picture the app paints itself, replacing the last one under the same name.
fn picture(ui: &Ui, name: &str, painted: Option<(egui::ColorImage, Rect)>) -> egui::Shape {
    let Some((img, r)) = painted else { return egui::Shape::Noop };
    let id = ui.scope_id().with(name);
    let old = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id));
    let tex = match old {
        Some(mut t) => {
            t.set(img, egui::TextureOptions::LINEAR);
            t
        }
        None => {
            let t = ui.ctx().load_texture(name, img, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
            t
        }
    };
    egui::Shape::image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE)
}

/// Homography from the unit square onto a quad (p00, p10, p11, p01), as in the web lab.
fn square_to_quad(q: [Pos2; 4]) -> impl Fn(f32, f32) -> Pos2 {
    let [a0, a1, a2, a3] = q;
    let (x0, y0, x1, y1, x2, y2, x3, y3) = (a0.x, a0.y, a1.x, a1.y, a2.x, a2.y, a3.x, a3.y);
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
    let den = dx1 * dy2 - dx2 * dy1;
    let den = if den.abs() < 1e-9 { 1e-9 } else { den };
    let g = (sx * dy2 - dx2 * sy) / den;
    let h = (dx1 * sy - sx * dy1) / den;
    let (a, b, d, e) = (x1 - x0 + g * x1, x3 - x0 + h * x3, y1 - y0 + g * y1, y3 - y0 + h * y3);
    move |u, v| {
        let w = g * u + h * v + 1.0;
        pos2((a * u + b * v + x0) / w, (d * u + e * v + y0) / w)
    }
}

/// Which way the neck is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NeckView {
    /// Flat, nut on the left, low string at the bottom: the tab's layout.
    Across,
    /// Standing up, nut at the top, low string on the left: a guitar held up in front of you,
    /// and the layout of every chord chart.
    Upright,
    /// In perspective, as you see the neck looking down at your own guitar.
    Player,
}

impl NeckView {
    pub fn id(self) -> &'static str {
        match self {
            NeckView::Across => "across",
            NeckView::Upright => "upright",
            NeckView::Player => "player",
        }
    }
    pub fn from_id(id: &str) -> Option<NeckView> {
        [NeckView::Across, NeckView::Upright, NeckView::Player].into_iter().find(|v| v.id() == id)
    }
    pub fn next(self) -> NeckView {
        match self {
            NeckView::Across => NeckView::Upright,
            NeckView::Upright => NeckView::Player,
            NeckView::Player => NeckView::Across,
        }
    }
}

/// The four corners of the board on screen, in the order (nut, low string), (far end, low
/// string), (far end, high string), (nut, high string); and the size to reserve for it.
/// Left-handed mirrors left and right, the way the instrument itself is mirrored.
fn board_corners(r: Rect, view: NeckView, lefty: bool, s_n: usize) -> [Pos2; 4] {
    let q = match view {
        // the player's view goes through a camera instead: [`crate::camera`]
        NeckView::Across | NeckView::Player => [
            pos2(r.left() + 44.0, r.bottom() - 34.0),
            pos2(r.right() - 8.0, r.bottom() - 34.0),
            pos2(r.right() - 8.0, r.top() + 6.0),
            pos2(r.left() + 44.0, r.top() + 6.0),
        ],
        NeckView::Upright => {
            let bw = upright_board_width(s_n);
            let (x0, x1) = (r.center().x - bw / 2.0, r.center().x + bw / 2.0);
            [pos2(x0, r.top() + 30.0), pos2(x0, r.bottom() - 8.0), pos2(x1, r.bottom() - 8.0), pos2(x1, r.top() + 30.0)]
        }
    };
    if lefty { q.map(|p| pos2(r.left() + r.right() - p.x, p.y)) } else { q }
}

fn upright_board_width(s_n: usize) -> f32 {
    38.0 * (s_n.max(2) - 1) as f32 / (1.0 - 2.0 * 0.09)
}

/// The neck between frets `lo` and `hi`, drawn the way `view` says.
#[allow(clippy::too_many_arguments)]
pub fn neck(ui: &mut Ui, tuning: &Tuning, dots: &[Dot], lo: i32, hi: i32, view: NeckView, lefty: bool, extra: &NeckExtra) {
    let player = view == NeckView::Player;
    let s_n = tuning.strings.len();
    let a = lo.max(1);
    let b = hi.max(a + 3);
    let open = a == 1;
    let w = ui.available_width().clamp(320.0, 980.0);
    let h = match view {
        NeckView::Player => w * 0.28,
        NeckView::Across => 26.0 * (s_n as f32 - 1.0) + 64.0,
        // about the height a fret takes in a chord chart, a little more down low
        NeckView::Upright => ((b - a + 1) as f32 * 58.0 + 70.0).clamp(280.0, 620.0),
    };
    // the palm sits beyond the highest string: room for it above the board
    let room = match view {
        NeckView::Upright => 0.0,
        _ if extra.hand.is_none() => 0.0,
        NeckView::Across => 92.0,
        NeckView::Player => 118.0,
    };
    let (rect, _) = ui.allocate_exact_size(vec2(w, h + room), Sense::hover());
    let p = ui.painter_at(rect);
    let faint = ui.visuals().weak_text_color();
    let u0 = fret_pos(a - 1) - if open { 0.045 } else { 0.012 };
    let u1 = fret_pos(b) + 0.006;
    let uu = |x: f64| ((x - u0) / (u1 - u0)) as f32;
    let edge = 0.09f32;
    let vv = |s: usize| edge + (s as f32 / (s_n.max(2) - 1) as f32) * (1.0 - 2.0 * edge);
    let r = rect;
    let proj = square_to_quad(board_corners(Rect::from_min_max(rect.min + vec2(0.0, room), rect.max), view, lefty, s_n));
    let dims = Neck::of(s_n, is_bass(tuning));
    let frame = Rect::from_min_max(rect.min + vec2(34.0, room + 8.0), rect.max - vec2(12.0, 44.0));
    let cam = Camera::new(&dims, u0 * dims.scale, u1 * dims.scale, frame, lefty);
    // a point of the board, `z` mm above it (the flat views look straight down on it)
    let on_neck = |x: f64, v: f32, z: f64| {
        let x = x * dims.scale;
        cam.place([x, (v as f64 - 0.5) * dims.width(x), z]).0
    };
    let at = |x: f64, v: f32| if player { on_neck(x, v, 0.0) } else { proj(uu(x), v) };
    // screen directions at a point: along the string toward the bridge, and across it from the
    // low string toward the high one. Text and arrows use these, so they follow any orientation.
    let along = |x: f64, v: f32| (at(x + 0.002, v) - at(x, v)).normalized();
    let across = |x: f64, v: f32| (at(x, v + 0.01) - at(x, v)).normalized();
    let scale_at = |x: f64, v: f32| {
        let (p1, p2) = (at(x, v - 0.02), at(x, v + 0.02));
        // how wide the board is here, relative to the near end of the web lab's 660-wide drawing
        (p2 - p1).length() / 0.04 / (150.0 * w / 660.0)
    };
    // the board, and in the player's view the side of the neck you see from above
    let thumb_under = p.add(egui::Shape::Noop);
    let board = vec![at(u0, 0.0), at(u1, 0.0), at(u1, 1.0), at(u0, 1.0)];
    if player {
        let (bl, br) = (at(u0, 0.0), at(u1, 0.0));
        p.add(egui::Shape::convex_polygon(vec![bl, br, on_neck(u1, 0.06, -15.0), on_neck(u0, 0.06, -13.0)], WOOD_SIDE, Stroke::NONE));
    }
    p.add(egui::Shape::convex_polygon(board, WOOD, Stroke::NONE));
    let mid = |f: i32| if f == 0 { fret_pos(0) - 0.026 } else { fret_pos(f - 1) + 0.62 * (fret_pos(f) - fret_pos(f - 1)) };
    for f in a..=b {
        if [3, 5, 7, 9, 0].contains(&(f % 12)) {
            let x = mid(f) - 0.12 * (fret_pos(f) - fret_pos(f - 1));
            let vs: &[f32] = if f % 12 == 0 { &[0.3, 0.7] } else { &[0.5] };
            for &v in vs {
                let k = scale_at(x, v);
                let c = at(x, v);
                p.add(egui::Shape::ellipse_filled(
                    c,
                    vec2(6.0 * k + 2.0, if player { 3.2 * k + 1.0 } else { 6.0 * k + 2.0 }),
                    Color32::from_rgba_unmultiplied(0xe9, 0xc8, 0x96, 70),
                ));
            }
        }
    }
    for k in (a - 1)..=b {
        let (p1, p2) = (at(fret_pos(k), 0.0), at(fret_pos(k), 1.0));
        p.line_segment([p1, p2], if k == 0 { Stroke::new(5.0, BONE) } else { Stroke::new(2.0, FRET) });
    }
    // fractional string positions: a finger reaches between and beyond them
    let vs = |x: f64| edge + (x / (s_n.max(2) - 1) as f64) as f32 * (1.0 - 2.0 * edge);
    let widths = [2.2, 1.9, 1.6, 1.3, 1.05, 0.9];
    let string_col = Color32::from_rgb(0xdd, 0xd2, 0xc2);
    let spacing = (1.0 - 2.0 * edge) / (s_n.max(2) - 1) as f32;
    let moving = |s: usize| extra.motion.iter().find(|m| m.s == s);
    // sideways push of a bend at x: largest at the finger, nothing at the nut and the bridge.
    // Treble strings are pushed toward the bass side, bass strings pulled toward the treble.
    let bend_dv = |m: &StringMotion, x: f64| -> f32 {
        if m.bend <= 0.0 {
            return 0.0;
        }
        let xf = finger_pos(m.fret).clamp(0.01, 0.99);
        let tri = if x < xf { x / xf } else { (1.0 - x) / (1.0 - xf) };
        let side = if m.s * 2 >= s_n { -1.0 } else { 1.0 };
        // a whole-step bend moves the string most of the way to its neighbour
        side * (m.bend / 2.0).min(1.6) * 0.8 * spacing * tri.clamp(0.0, 1.0) as f32
    };
    // the fretting hand: posed on the neck, its thumb behind the board, the rest over the notes
    let body = extra.hand.as_ref().map(|h| {
        let nut = at(0.0, 0.5);
        let (ex, ey) = (along(0.0, 0.5), across(0.0, 0.5));
        let fret_px = (at(finger_pos(h.index + 3.0), 0.5) - at(finger_pos(h.index), 0.5)).length() / 3.0;
        // the flat views are not to scale: there the hand is as big as the drawing has room for
        let m = if player { 1.0 } else { (0.62 * (at(0.5, vv(1)) - at(0.5, vv(0))).length()).min(0.27 * fret_px) as f64 / 6.6 };
        let unit_x = |x: f64| if player { x * dims.scale } else { (at(x, 0.5) - nut).dot(ex) as f64 / m };
        let targets = h.fingers.map(|f| {
            let x = finger_pos(f.fret);
            let bend = f.string.and_then(&moving).map_or(0.0, |m| bend_dv(m, x));
            let v = (vs(f.reach) + bend - 0.5) as f64;
            let y = if player { v * dims.width(x * dims.scale) } else { v * (at(x, 1.0) - at(x, 0.0)).length() as f64 / m };
            Target { x: unit_x(x), y, press: f.press as f64, barre: f.barre }
        });
        let xc = finger_pos(h.index + 1.5);
        let half = if player { dims.width(xc * dims.scale) / 2.0 } else { (at(xc, 1.0) - at(xc, 0.0)).length() as f64 / 2.0 / m };
        let fret = (unit_x(finger_pos(h.index + 3.0)) - unit_x(finger_pos(h.index))) / 3.0;
        // high up the frets are narrower than the fingers: they squeeze together
        let size = if player { (fret / 19.0).clamp(0.78, 1.0) } else { 1.0 };
        let spread = if player { 19.0 * size + 0.2 * (fret - 19.0).max(0.0) } else { (0.62 * fret).max(17.0) };
        let body = glove::pose(&targets, half, size, spread, unit_x(fret_posf(18.0)));
        let k0 = cam.place([xc * dims.scale, 0.0, 0.0]).1;
        let place = |q: V3| {
            if player {
                let (c, k) = cam.place(q);
                (c, k, -cam.depth(q) * k0)
            } else {
                (nut + (ex * q[0] as f32 + ey * q[1] as f32) * m as f32, m, q[2] * m)
            }
        };
        let (over, under) = glove::blobs(&body, size, &place);
        // the wrist dissolves before the edge of the picture
        let knuckle = place(body.fingers[1][0]).0 + (place(body.fingers[2][0]).0 - place(body.fingers[1][0]).0) / 2.0;
        let wrist = place(body.palm[1].b).0;
        let d = wrist - knuckle;
        let room = |p: f32, d: f32, lo: f32, hi: f32| {
            if d > 0.01 {
                (hi - p) / d
            } else if d < -0.01 {
                (lo - p) / d
            } else {
                1.0
            }
        };
        let k = room(knuckle.x, d.x, rect.left(), rect.right()).min(room(knuckle.y, d.y, rect.top(), rect.bottom())).clamp(0.05, 1.0);
        let fade = Some((knuckle, knuckle + d * k));
        let ppp = ui.ctx().pixels_per_point();
        let marks: Vec<(Pos2, f32, usize)> = (0..4)
            .filter(|&k| h.fingers[k].press > 0.5)
            .map(|k| {
                let ((c, s, _), (c2, ..)) = (place(body.fingers[k][1]), place(body.fingers[k][2]));
                (c + (c2 - c) * 0.35, (8.2 * size * s) as f32, k + 1)
            })
            .collect();
        p.set(thumb_under, picture(ui, "thumb", glove::paint(&under, rect, ppp, None)));
        (picture(ui, "hand", glove::paint(&over, rect, ppp, fade)), marks)
    });
    for s in 0..s_n {
        // a seven-string's extra string is the thickest; the other six as on a six-string
        let width = if s_n > widths.len() {
            if s < s_n - widths.len() { 2.5 } else { widths[s - (s_n - widths.len())] }
        } else {
            widths.get(s).copied().unwrap_or(1.0)
        };
        let Some(m) = moving(s).filter(|m| m.ring > 0.01 || m.bend > 0.01) else {
            p.line_segment([at(u0, vv(s)), at(u1, vv(s))], Stroke::new(width, string_col));
            continue;
        };
        // the string vibrates between the fret that stops it and the bridge: a node at the fret,
        // widest toward the bridge end of what is in view
        let node = if m.fret < 0.5 { 0.0 } else { fret_posf(m.fret.round().max(1.0)) };
        let shape = |x: f64| if x <= node { 0.0 } else { (std::f64::consts::PI * (x - node) / (1.0 - node)).sin() };
        let top = shape(u1.min(0.5 + node / 2.0)).max(1e-3);
        let amp = |x: f64| m.ring * 0.42 * spacing * (shape(x) / top).clamp(0.0, 1.0).sqrt() as f32;
        // the first instant of a pick or strum: the string is pulled aside before it rings
        let pull = match m.attack {
            Attack::Pick | Attack::Strum { .. } if m.since < 0.04 => {
                let dir = if matches!(m.attack, Attack::Strum { down: false }) { -1.0 } else { 1.0 };
                dir * (1.0 - (m.since / 0.04) as f32)
            }
            _ => 0.0,
        };
        let n = 64;
        let xs: Vec<f64> = (0..=n).map(|i| u0 + (u1 - u0) * i as f64 / n as f64).collect();
        let mid: Vec<Pos2> = xs.iter().map(|&x| at(x, vv(s) + bend_dv(m, x) + pull * amp(x))).collect();
        if pull == 0.0 && m.ring > 0.01 {
            // a ringing string is a blur, the way the eye sees it
            let a = (30.0 + 70.0 * m.ring.min(1.0)) as u8;
            let blur = Color32::from_rgba_unmultiplied(0xef, 0xe3, 0xcd, a);
            for w in xs.windows(2) {
                let (x0, x1) = (w[0], w[1]);
                let (b0, b1) = (vv(s) + bend_dv(m, x0), vv(s) + bend_dv(m, x1));
                let quad = vec![at(x0, b0 - amp(x0)), at(x1, b1 - amp(x1)), at(x1, b1 + amp(x1)), at(x0, b0 + amp(x0))];
                p.add(egui::Shape::convex_polygon(quad, blur, Stroke::NONE));
            }
        }
        p.add(egui::Shape::line(mid, Stroke::new(width + 0.4, string_col)));
    }
    for &s in &extra.muted {
        if s < s_n {
            // in the open-string column, where an open string's marker would be: "don't play this one"
            // up the neck there is no open-string column: mark it at the board's near edge
            let xm = if open { mid(0) } else { u0 + 0.35 * (fret_pos(a) - fret_pos(a - 1)).min(0.03) };
            let c = at(xm, vv(s));
            let r = if player { 6.0 * scale_at(xm, vv(s)) } else { 6.5 };
            let st = Stroke::new(2.2, WARN);
            p.line_segment([c + vec2(-r, -r), c + vec2(r, r)], st);
            p.line_segment([c + vec2(-r, r), c + vec2(r, -r)], st);
        }
    }
    // a strum: the pick crossing the strings, and which way it goes
    let strum = extra.motion.iter().filter_map(|m| if let Attack::Strum { down } = m.attack { Some((down, m.since)) } else { None }).fold(
        None,
        |acc: Option<(bool, f64)>, (d, t)| match acc {
            Some((_, best)) if best >= t => acc,
            _ => Some((d, t)),
        },
    );
    if let Some((down, since)) = strum {
        let played = extra.motion.len().max(1);
        let sweep = (since / (STRUM_STEP * played as f64 + 0.02)).clamp(0.0, 1.0) as f32;
        if since < 0.45 {
            let (v_from, v_to) = if down { (-0.04, 1.04) } else { (1.04, -0.04) };
            let v = v_from + (v_to - v_from) * sweep;
            let fade = (1.0 - (since / 0.45) as f32).clamp(0.0, 1.0);
            let x = u1 - 0.18 * (u1 - u0);
            let c = at(x, v);
            // the pick points the way it travels: a down-stroke goes from the low string to the high
            let dir = if down { across(x, v) } else { -across(x, v) };
            let side = vec2(-dir.y, dir.x);
            p.add(egui::Shape::convex_polygon(
                vec![c - dir * 6.0 - side * 7.0, c + dir * 9.0, c - dir * 6.0 + side * 7.0],
                ACCENT.gamma_multiply(fade),
                Stroke::new(1.0, BONE.gamma_multiply(fade)),
            ));
            let end = if down { 1.0 } else { 0.0 };
            let past = if down { across(x, end) } else { -across(x, end) };
            p.text(
                at(x, end) + past * 22.0,
                Align2::CENTER_CENTER,
                if down { "↓ down" } else { "↑ up" },
                FontId::proportional(13.0),
                BONE.gamma_multiply(fade),
            );
        }
    }
    let labels = string_labels(tuning);
    for (i, l) in labels.iter().enumerate() {
        let s = s_n - 1 - i;
        p.text(at(u0, vv(s)) - along(u0, vv(s)) * 14.0, Align2::CENTER_CENTER, l, FontId::proportional(12.0), faint);
    }
    for k in a..=b {
        p.text(
            at(mid(k), 0.0) - across(mid(k), 0.0) * if player { 28.0 } else { 18.0 },
            Align2::CENTER_CENTER,
            k.to_string(),
            FontId::proportional(12.0),
            faint,
        );
    }
    // far dots first, so nearer ones overlap them
    let mut order: Vec<&Dot> = dots.iter().filter(|d| if d.f == 0 { open } else { d.f >= a && d.f <= b }).collect();
    let rank = |k: DotKind| match k {
        DotKind::Ghost => 0,
        DotKind::GhostRoot => 1,
        DotKind::Play => 2,
        DotKind::Root => 3,
    };
    order.sort_by_key(|d| (std::cmp::Reverse(if player { d.s } else { 0 }), rank(d.kind), d.active));
    let mut names = Vec::new();
    for d in order {
        // the note being played follows its string: along a slide, sideways in a bend
        let m = if d.active { moving(d.s) } else { None };
        let (x, v) = match m {
            Some(m) => {
                let x = finger_pos(m.fret);
                (x, vv(d.s) + bend_dv(m, x))
            }
            None => (mid(d.f), vv(d.s)),
        };
        let c = at(x, v);
        let k = if player { scale_at(x, v) } else { 1.0 };
        let mut rad = if player { 12.0 * (0.62 + 0.5 * k) + 2.0 } else { 11.0 };
        if player {
            // a long stretch of neck is drawn small: the notes of two strings must not run together
            let gap = (at(x, vv(1)) - at(x, vv(0))).length();
            rad = rad.min(0.6 * gap).max(7.5);
        }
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
                    p.circle_stroke(c - across(x, v) * (6.0 * f), rad * 0.9, Stroke::new(1.5, BONE.gamma_multiply(f)));
                }
                _ => {}
            }
            if let Some(l) = &m.label {
                // above the dot, or below it on the edge string where above would leave the board
                // (the hand's finger comes from above, and would cover it)
                let up = extra.hand.is_none() && c.y - rad - 18.0 >= r.top();
                let at_l = if up { c - vec2(0.0, rad + 10.0) } else { c + vec2(0.0, rad + 10.0) };
                let g = p.layout_no_wrap(l.clone(), FontId::proportional(12.0), BONE);
                let bg = egui::Rect::from_center_size(at_l, g.size() + vec2(8.0, 2.0));
                names.push((bg, g));
            }
        }
        let squash = if player { 0.72 } else { 1.0 };
        let (fill, stroke, text) = match (d.kind, d.active) {
            (_, true) => (ACCENT, Stroke::new(2.0, BONE), Color32::WHITE),
            (DotKind::Play, _) => (Color32::from_rgb(0x18, 0x10, 0x0c), Stroke::new(1.5, BONE), BONE),
            (DotKind::Root, _) => (BONE, Stroke::new(1.5, BONE), Color32::from_rgb(0x2b, 0x17, 0x0e)),
            (DotKind::Ghost, _) => (Color32::TRANSPARENT, Stroke::new(1.2, BONE.gamma_multiply(0.55)), BONE.gamma_multiply(0.7)),
            (DotKind::GhostRoot, _) => (Color32::TRANSPARENT, Stroke::new(1.6, BONE.gamma_multiply(0.8)), BONE.gamma_multiply(0.85)),
        };
        if matches!(d.kind, DotKind::Root | DotKind::GhostRoot) {
            let rr = Rect::from_center_size(c, vec2(rad * 2.0, rad * 2.0 * squash));
            p.rect(rr, CornerRadius::same((rad * 0.4) as u8), fill, stroke, StrokeKind::Middle);
        } else {
            p.add(egui::Shape::Ellipse(egui::epaint::EllipseShape {
                center: c,
                radius: vec2(rad, rad * squash),
                fill,
                stroke,
                angle: 0.0,
            }));
        }
        if !d.label.is_empty() {
            p.text(c, Align2::CENTER_CENTER, &d.label, FontId::proportional((rad * 1.0).max(9.0)), text);
        }
    }
    if let Some((hand, marks)) = body {
        p.add(hand);
        // which finger it is, on its middle joint: the note stays readable under the tip
        for (c, r, k) in marks {
            p.text(c, Align2::CENTER_CENTER, k.to_string(), FontId::proportional((r * 1.35).clamp(10.0, 17.0)), HAND_INK);
        }
    }
    // technique names on top of everything
    for (bg, g) in names {
        p.rect_filled(bg, 3.0, Color32::from_black_alpha(190));
        p.galley(bg.center() - g.size() / 2.0, g, BONE);
    }
}

/// A big, plain progress bar for a song region.
/// The whole track as a strip: each phrase a block, the one being studied lit, how far it has
/// played, and a playhead. Returns the block that was clicked.
pub fn timeline(ui: &mut Ui, secs: f64, segs: &[(f64, f64)], sel: Option<usize>, region: (f64, f64), pos: Option<f64>) -> Option<usize> {
    use crate::theme;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 18.0), Sense::click());
    let p = ui.painter_at(rect.expand(8.0));
    let secs = secs.max(0.01);
    let x = |t: f64| rect.left() + (t.clamp(0.0, secs) / secs) as f32 * rect.width();
    let cy = rect.center().y;
    let band = |a: f64, b: f64, h: f32| Rect::from_x_y_ranges(x(a)..=x(b).max(x(a) + 2.0), cy - h..=cy + h);
    p.rect_filled(band(0.0, secs, 3.0), 3.0, theme::TROUGH);
    let hover_t = resp.hover_pos().map(|h| ((h.x - rect.left()) / rect.width()) as f64 * secs);
    let mut clicked = None;
    for (k, &(a, b)) in segs.iter().enumerate() {
        let hov = hover_t.is_some_and(|t| t >= a && t < b);
        let col = if Some(k) == sel {
            theme::ACCENT_TINT
        } else if hov {
            theme::HOVER
        } else {
            theme::RAISED
        };
        let mut r = band(a, b, 5.0);
        r.max.x = (r.max.x - 1.5).max(r.min.x + 2.0);
        p.rect_filled(r, 3.0, col);
        if hov && resp.clicked() {
            clicked = Some(k);
        }
    }
    let (a, b) = region;
    if let Some(t) = pos.filter(|&t| t >= a) {
        p.rect_filled(band(a, t.min(b), 5.0), 3.0, ACCENT);
        p.circle_filled(pos2(x(t), cy), 7.0, BONE);
        p.circle_stroke(pos2(x(t), cy), 7.0, Stroke::new(2.0, ACCENT));
    }
    if !segs.is_empty() && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    clicked
}

#[cfg(test)]
mod view_tests {
    use super::*;

    #[test]
    fn every_view_round_trips_through_its_saved_name() {
        for v in [NeckView::Across, NeckView::Upright, NeckView::Player] {
            assert_eq!(NeckView::from_id(v.id()), Some(v));
        }
        assert_eq!(NeckView::from_id("sideways"), None);
        // V walks through all three and comes back
        assert_eq!(NeckView::Across.next().next().next(), NeckView::Across);
    }

    #[test]
    fn upright_puts_the_nut_on_top_and_the_low_string_on_the_left() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0));
        let [nut_low, far_low, _, nut_high] = board_corners(r, NeckView::Upright, false, 6);
        assert!(nut_low.y < far_low.y, "the neck runs downward from the nut");
        assert!(nut_low.x < nut_high.x, "low string on the left, as on a chord chart");
        assert!((nut_low.x + nut_high.x) / 2.0 - r.center().x < 0.5, "centred");
    }

    #[test]
    fn left_handed_mirrors_every_view_and_nothing_else() {
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(800.0, 400.0));
        for v in [NeckView::Across, NeckView::Upright, NeckView::Player] {
            let right = board_corners(r, v, false, 6);
            let left = board_corners(r, v, true, 6);
            for (a, b) in right.iter().zip(left.iter()) {
                assert!((a.y - b.y).abs() < 1e-4, "{v:?}: heights stay");
                assert!((a.x - r.center().x + (b.x - r.center().x)).abs() < 1e-3, "{v:?}: mirrored about the middle");
            }
        }
        // across, left-handed: the nut is on the right
        let [nut, far, _, _] = board_corners(r, NeckView::Across, true, 6);
        assert!(nut.x > far.x);
    }
}
