//! Pictures drawn from data: the tab, the neck (flat diagram or the player's-eye view) and the
//! chord chart cells. The same geometry as the web lab, painted with egui.
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::collections::HashMap;
use woodshed_core::fretboard::string_labels;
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
    1.0 - 2f64.powf(-k as f64 / 12.0)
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

/// The neck between frets `lo` and `hi`. `player`: as you see it looking down at your guitar.
pub fn neck(ui: &mut Ui, tuning: &Tuning, dots: &[Dot], lo: i32, hi: i32, player: bool) {
    let s_n = tuning.strings.len();
    let a = lo.max(1);
    let b = hi.max(a + 3);
    let open = a == 1;
    let w = ui.available_width().clamp(320.0, 980.0);
    let h = if player { w * 0.27 } else { 26.0 * (s_n as f32 - 1.0) + 64.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = ui.painter_at(rect);
    let faint = ui.visuals().weak_text_color();
    let u0 = fret_pos(a - 1) - if open { 0.045 } else { 0.012 };
    let u1 = fret_pos(b) + 0.006;
    let uu = |x: f64| ((x - u0) / (u1 - u0)) as f32;
    let edge = 0.09f32;
    let vv = |s: usize| edge + (s as f32 / (s_n.max(2) - 1) as f32) * (1.0 - 2.0 * edge);
    let r = rect;
    let quad = if player {
        // near (bass) edge at the bottom; the treble edge and the headstock end recede
        [
            pos2(r.left() + 0.055 * w, r.top() + 0.188 * w),
            pos2(r.right() - 0.045 * w, r.top() + 0.224 * w),
            pos2(r.right() - 0.097 * w, r.top() + 0.01 * w),
            pos2(r.left() + 0.18 * w, r.top() + 0.068 * w),
        ]
    } else {
        [
            pos2(r.left() + 44.0, r.bottom() - 34.0),
            pos2(r.right() - 8.0, r.bottom() - 34.0),
            pos2(r.right() - 8.0, r.top() + 6.0),
            pos2(r.left() + 44.0, r.top() + 6.0),
        ]
    };
    let proj = square_to_quad(quad);
    let at = |x: f64, v: f32| proj(uu(x), v);
    let scale_at = |x: f64, v: f32| {
        let (p1, p2) = (at(x, v - 0.02), at(x, v + 0.02));
        // how wide the board is here, relative to the near end of the web lab's 660-wide drawing
        (p2 - p1).length() / 0.04 / (150.0 * w / 660.0)
    };
    // the board, and in the player's view the side of the neck you see from above
    let board = vec![at(u0, 0.0), at(u1, 0.0), at(u1, 1.0), at(u0, 1.0)];
    if player {
        let (bl, br) = (at(u0, 0.0), at(u1, 0.0));
        p.add(egui::Shape::convex_polygon(vec![bl, br, br + vec2(0.0, 16.0), bl + vec2(0.0, 11.0)], WOOD_SIDE, Stroke::NONE));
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
    let widths = [2.2, 1.9, 1.6, 1.3, 1.05, 0.9];
    for s in 0..s_n {
        p.line_segment(
            [at(u0, vv(s)), at(u1, vv(s))],
            Stroke::new(widths.get(s).copied().unwrap_or(1.0), Color32::from_rgb(0xdd, 0xd2, 0xc2)),
        );
    }
    let labels = string_labels(tuning);
    for (i, l) in labels.iter().enumerate() {
        let s = s_n - 1 - i;
        p.text(at(u0, vv(s)) - vec2(8.0, 0.0), Align2::RIGHT_CENTER, l, FontId::proportional(12.0), faint);
    }
    for k in a..=b {
        p.text(
            at(mid(k), 0.0) + vec2(0.0, if player { 28.0 } else { 18.0 }),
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
    for d in order {
        let (x, v) = (mid(d.f), vv(d.s));
        let c = at(x, v);
        let k = if player { scale_at(x, v) } else { 1.0 };
        let rad = if player { 12.0 * (0.62 + 0.5 * k) + 2.0 } else { 11.0 };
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
}

/// A big, plain progress bar for a song region.
pub fn progress(ui: &mut Ui, frac: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(2), ui.visuals().faint_bg_color);
    let mut done = rect;
    done.set_width(rect.width() * frac.clamp(0.0, 1.0));
    p.rect_filled(done, CornerRadius::same(2), ACCENT);
}
