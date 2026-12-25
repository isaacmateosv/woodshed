//! Pictures drawn from data: the tab and the timeline. The neck has [`crate::neck`].

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::collections::HashMap;
use woodshed_core::fretboard::string_labels;
use woodshed_core::score::Verdict;
use woodshed_core::types::{Articulation, BeatGrid, Note, Tuning};

pub const ACCENT: Color32 = Color32::from_rgb(0xe0, 0x4a, 0x3f);
pub const BONE: Color32 = Color32::from_rgb(0xef, 0xe3, 0xcd);
pub const GOOD: Color32 = Color32::from_rgb(0x3f, 0xa3, 0x5b);
pub const WARN: Color32 = Color32::from_rgb(0xd8, 0x9a, 0x2b);

pub fn verdict_color(v: Verdict) -> Color32 {
    match v {
        Verdict::Hit => GOOD,
        Verdict::Late | Verdict::Early | Verdict::Octave => WARN,
        Verdict::Wrong | Verdict::Missed => ACCENT,
    }
}

/// What the tab shows.
pub struct Tab<'a> {
    pub notes: &'a [Note],
    /// the notes of the phrase on show
    pub idx: &'a [usize],
    pub tuning: &'a Tuning,
    /// song time at the phrase's two ends
    pub span: (f64, f64),
    /// the playhead, and whether it is moving
    pub at: f64,
    pub live: bool,
    /// after a scored take: how each note went
    pub verdicts: &'a HashMap<usize, Verdict>,
    pub grid: &'a BeatGrid,
    /// the phrase after this one, its notes and its name: how it starts is shown ahead of time,
    /// since playing goes straight on to it
    pub next: Option<(&'a [usize], &'a str)>,
    /// how many lines there is room for
    pub rows: usize,
}

/// How a note is written on the tab: how it is played, its fret, and what happens to it then.
fn tab_text(n: &Note, f: i32) -> (&'static str, String, String) {
    let how = match n.art {
        Articulation::Hammer => "h",
        Articulation::Pull => "p",
        Articulation::Slide => "/",
        Articulation::Tap => "t",
        _ => "",
    };
    let bend = n.bend.map_or("", |b| if (b - 2.0).abs() < 0.3 { "b" } else { "b½" });
    (how, f.to_string(), format!("{bend}{}", if n.vib.is_some() { "~" } else { "" }))
}

/// A note on the tab before it has its place: when, on which string, and how wide it is written.
#[derive(Clone, Copy)]
struct Mark {
    t: f64,
    s: usize,
    w: f32,
}

/// A line of the tab: the places (song time, x from its start) between which time runs evenly.
struct Line(Vec<(f64, f32)>);

impl Line {
    /// Lays out the marks from `t0` to `t1` with `per_s` points to a second, but never so close that
    /// two of them run into each other.
    fn new(marks: &[Mark], (t0, t1): (f64, f64), per_s: f32) -> Line {
        const APART: f32 = 13.0;
        let mut at = vec![(t0, 0.0f32)];
        // where the writing on each string ends
        let mut used: HashMap<usize, f32> = HashMap::new();
        let mut k = 0;
        while k < marks.len() {
            // notes struck together stand under each other
            let t = marks[k].t;
            let n = marks[k..].iter().take_while(|m| m.t - t < 0.012).count();
            let (t_last, x_last) = at[at.len() - 1];
            let mut x = x_last + (t - t_last).max(0.0) as f32 * per_s;
            x = x.max(if k == 0 { 9.0 } else { x_last + APART });
            for m in &marks[k..k + n] {
                x = x.max(used.get(&m.s).map_or(0.0, |u| u + 3.0));
            }
            for m in &marks[k..k + n] {
                used.insert(m.s, x + m.w);
            }
            at.push((t.max(t_last + 1e-6), x));
            k += n;
        }
        let (t_last, x_last) = at[at.len() - 1];
        let end = used.values().fold(x_last + (t1 - t_last).max(0.0) as f32 * per_s, |e, &u| e.max(u + 2.0));
        at.push((t1.max(t_last + 1e-6), end));
        Line(at)
    }

    fn width(&self) -> f32 {
        self.0[self.0.len() - 1].1
    }

    /// As wide as `w`, if the marks fit.
    fn fit(marks: &[Mark], span: (f64, f64), w: f32) -> Option<Line> {
        if Line::new(marks, span, 0.0).width() > w {
            return None;
        }
        let (mut lo, mut hi) = (0.0, w / (span.1 - span.0).max(0.05) as f32);
        for _ in 0..24 {
            let k = (lo + hi) / 2.0;
            if Line::new(marks, span, k).width() > w { hi = k } else { lo = k }
        }
        Some(Line::new(marks, span, lo))
    }

    fn x(&self, t: f64) -> f32 {
        let k = self.0.partition_point(|p| p.0 <= t).clamp(1, self.0.len() - 1);
        let ((ta, xa), (tb, xb)) = (self.0[k - 1], self.0[k]);
        xa + (xb - xa) * ((t - ta) / (tb - ta)).clamp(0.0, 1.0) as f32
    }

    fn t(&self, x: f32) -> f64 {
        let k = self.0.partition_point(|p| p.1 <= x).clamp(1, self.0.len() - 1);
        let ((ta, xa), (tb, xb)) = (self.0[k - 1], self.0[k]);
        ta + (tb - ta) * ((x - xa) / (xb - xa).max(1e-3)).clamp(0.0, 1.0) as f64
    }
}

/// Where to break a phrase into `n` lines that are about equally full, best of all at a bar line:
/// the marks each line starts with.
fn breaks(marks: &[Mark], n: usize, bars: &[f64]) -> Vec<usize> {
    let mut cuts = vec![0];
    for j in 1..n {
        let want = marks.len() as f32 * j as f32 / n as f32;
        let cost = |k: usize| {
            let on_bar = bars.iter().any(|b| (b - marks[k].t).abs() < 0.06);
            (k as f32 - want).abs() - if on_bar { 0.2 * marks.len() as f32 / n as f32 } else { 0.0 }
        };
        let first = cuts[j - 1] + 1;
        // never between notes struck together
        let best = (first..marks.len()).filter(|&k| marks[k].t - marks[k - 1].t >= 0.012).min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
        cuts.push(best.unwrap_or(marks.len()));
    }
    cuts
}

/// The tab of a phrase, time running left to right, highest string on top, the beats counted
/// underneath. A phrase with a lot of notes goes on over a second line, or a third. Returns the
/// song time of the note (or the place) that was pressed.
pub fn tab(ui: &mut Ui, t: &Tab) -> Option<f64> {
    use crate::theme;
    const LEFT: f32 = 30.0;
    let ns = t.tuning.strings.len();
    let faint = theme::TEXT3;
    let w = ui.available_width().max(200.0);
    let room = w - LEFT - 6.0;

    let write = |ui: &Ui, i: usize, size: f32, dim: f32, on: bool| {
        let n = &t.notes[i];
        let (how, fret, then) = tab_text(n, n.fret?);
        let ink = theme::TEXT.gamma_multiply(dim);
        let quiet = if on { ink } else { theme::TEXT2.gamma_multiply(dim) };
        let mut job = egui::text::LayoutJob::default();
        let mut add = |s: &str, font: FontId, col: Color32| {
            job.append(s, 0.0, egui::TextFormat { font_id: font, color: col, valign: egui::Align::Center, ..Default::default() });
        };
        // the fret is what is read first
        add(how, FontId::proportional(size - 2.0), quiet);
        add(&fret, FontId::new(size, theme::semibold()), ink);
        add(&then, FontId::proportional(size - 1.0), quiet);
        Some(ui.fonts_mut(|f| f.layout_job(job)))
    };
    let marks = |ui: &Ui, idx: &[usize], size: f32| -> Vec<Mark> {
        let on = |&i: &usize| Some(Mark { t: t.notes[i].t, s: t.notes[i].string?, w: write(ui, i, size, 1.0, false)?.size().x + 8.0 });
        idx.iter().filter_map(on).collect()
    };

    // the notes at the best size and on the fewest lines that hold them; what comes next is shown
    // at the end of the last, and of each if there is no room for them all
    let preview = 0.18 * room;
    let rows = t.rows.max(1);
    let mut lay: Option<(Vec<Line>, f32)> = None;
    for (n, size) in [(1, 14.0), (1, 12.5), (2, 13.0), (3, 13.0), (4, 12.0)] {
        let m = marks(ui, t.idx, size);
        let g = t.grid;
        let bar = if g.beats_per_bar == 0 { 4 } else { g.beats_per_bar };
        let bars: Vec<f64> = g.beats.iter().skip(g.downbeat % bar).step_by(bar).copied().collect();
        let cuts = breaks(&m, n, &bars);
        let lines: Option<Vec<Line>> = (0..n)
            .map(|j| {
                let (a, b) = (cuts[j], cuts.get(j + 1).copied().unwrap_or(m.len()));
                let from = if j == 0 { t.span.0 } else { m.get(a)?.t - 0.03 };
                let to = m.get(b).filter(|_| j + 1 < n).map_or(t.span.1, |m| m.t - 0.03);
                Line::fit(&m[a..b], (from, to), if n > rows || j + 1 == n && t.next.is_some() { room - preview } else { room })
            })
            .collect();
        if let Some(lines) = lines {
            lay = Some((lines, size));
            break;
        }
    }
    // more notes than four lines hold: then they do run into each other
    let (lines, size) = lay.unwrap_or_else(|| (vec![Line(vec![(t.span.0, 0.0), (t.span.1.max(t.span.0 + 0.1), room - preview)])], 11.0));

    // the lines on show: with more than there is room for, the page turns with the playhead
    let shown = lines.len().min(rows);
    let here = lines.iter().rposition(|l| t.at >= l.0[0].0).unwrap_or(0);
    let top = here.min(lines.len() - shown);
    let tight = shown > 1 || rows == 1;
    let row = if tight { 15.0 } else { 18.0 };
    let tall = row * (ns as f32 - 1.0) + if tight { 34.0 } else { 40.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, tall * shown as f32 + if tight { 4.0 } else { 0.0 }), Sense::click());
    let p = ui.painter_at(rect);
    let x0 = rect.left() + LEFT;
    let y_at = |j: usize, s: usize| rect.top() + 11.0 + tall * (j - top) as f32 + row * (ns - 1 - s) as f32;
    let foot = |j: usize| y_at(j, 0) + 10.0;
    let names = string_labels(t.tuning);
    // every note drawn, for the pointer: its line, where it is, and its song time
    let mut spots: Vec<(usize, f32, f64)> = Vec::new();
    let put = |j: usize, i: usize, x: f32, end: f32, ahead: bool| {
        let n = &t.notes[i];
        let Some(s) = n.string else { return };
        let y = y_at(j, s);
        let dim = if ahead { 0.45 } else { 1.0 };
        // how long it sounds, as a thin bar along the string
        p.line_segment([pos2(x, y), pos2(end, y)], Stroke::new(3.0, faint.gamma_multiply(0.5 * dim)));
        let on = t.live && !ahead && t.at >= n.t && t.at < n.t + n.d.max(0.08);
        let Some(g) = write(ui, i, size, dim, on) else { return };
        let r = Rect::from_x_y_ranges(x - 8.0..=x + g.size().x, y - row / 2.0..=y + row / 2.0);
        let fill = match t.verdicts.get(&i) {
            Some(v) => verdict_color(*v).gamma_multiply(0.55),
            None if on => ACCENT,
            None => theme::TROUGH,
        };
        p.rect_filled(r, CornerRadius::same(4), fill);
        p.galley(r.center() - g.size() / 2.0, g, theme::TEXT);
    };

    for (j, line) in lines.iter().enumerate().skip(top).take(shown) {
        let last = j + 1 == lines.len();
        let (t0, t1) = (line.0[0].0, line.0[line.0.len() - 1].0);
        let after = if last {
            t.next.map(|(idx, name)| (idx, format!("next: {name}")))
        } else {
            let rest = &t.idx[t.idx.partition_point(|&i| t.notes[i].t < t1)..];
            (j + 1 == top + shown).then(|| (rest, "goes on".to_string()))
        };
        let x1 = x0 + line.width();
        // bars and beats: the count under the lowest string, a line where a bar starts
        let g = t.grid;
        let bpb = if g.beats_per_bar == 0 { 4 } else { g.beats_per_bar } as i64;
        let first = g.beats.partition_point(|&b| b < t0);
        let beats: Vec<(i64, f32)> = g.beats[first..]
            .iter()
            .take_while(|&&b| b < t1)
            .enumerate()
            .map(|(k, &b)| ((first + k) as i64 - g.downbeat as i64, x0 + line.x(b)))
            .collect();
        let roomy = beats.windows(2).all(|w| w[1].1 - w[0].1 > 12.0);
        for (k, x) in beats {
            let n = k.rem_euclid(bpb);
            if n == 0 {
                // just before the note on it
                let x = x - 11.0;
                p.line_segment([pos2(x, y_at(j, ns - 1)), pos2(x, y_at(j, 0))], Stroke::new(1.0, theme::LINE.gamma_multiply(1.6)));
            }
            if n == 0 || roomy {
                let col = if n == 0 { theme::TEXT2 } else { faint };
                p.text(pos2(x, foot(j) + 9.0), Align2::CENTER_CENTER, (n + 1).to_string(), FontId::proportional(11.5), col);
            }
        }
        for s in 0..ns {
            let y = y_at(j, s);
            p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, faint.gamma_multiply(0.7)));
            if after.is_some() {
                p.line_segment([pos2(x1 + 10.0, y), pos2(x0 + room, y)], Stroke::new(1.0, faint.gamma_multiply(0.35)));
            }
            let l = names.get(ns - 1 - s).map_or("", |l| l.as_str());
            p.text(pos2(rect.left() + 12.0, y), Align2::CENTER_CENTER, l, FontId::proportional(12.0), faint);
        }
        for &i in t.idx {
            let n = &t.notes[i];
            if n.t >= t0 && n.t < t1 || last && n.t >= t1 {
                let x = x0 + line.x(n.t);
                put(j, i, x, (x0 + line.x(n.t + n.d)).min(x1), false);
                spots.push((j, x, n.t));
            }
        }
        if let Some((idx, name)) = after {
            let from = idx.first().map_or(0.0, |&i| t.notes[i].t);
            // about as far apart as here, from its first note on, as far as there is room
            let per_s = line.width() / (t1 - t0).max(0.2) as f32;
            let m = marks(ui, idx, size);
            let on = Line::new(&m, (from, from + 60.0), per_s);
            let fits: Vec<usize> = idx.iter().copied().filter(|&i| t.notes[i].string.is_some()).collect();
            for (m, i) in m.iter().zip(fits) {
                let x = x1 + 13.0 + on.x(m.t);
                if x + m.w - 8.0 > x0 + room {
                    break;
                }
                put(j, i, x, (x + t.notes[i].d as f32 * per_s).min(x0 + room), true);
                spots.push((j, x, t.notes[i].t));
            }
            let mut job = egui::text::LayoutJob::simple_singleline(name, FontId::proportional(11.5), faint);
            job.wrap = egui::text::TextWrapping::truncate_at_width(preview - 10.0);
            let g = ui.fonts_mut(|f| f.layout_job(job));
            p.galley(pos2(x1 + 10.0, foot(j) + 9.0 - g.size().y / 2.0), g, faint);
        }
        if t.at >= t0 && (t.at < t1 || last && t.at <= t1) {
            let col = if t.live { ACCENT } else { theme::TEXT2.gamma_multiply(0.6) };
            let x = x0 + line.x(t.at);
            p.line_segment([pos2(x, y_at(j, ns - 1) - 10.0), pos2(x, foot(j))], Stroke::new(2.0, col));
        }
    }

    let at = resp.hover_pos()?;
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    let j = top + (((at.y - rect.top()) / tall).max(0.0) as usize).min(shown - 1);
    let near = spots
        .iter()
        .filter(|s| s.0 == j)
        .min_by(|a, b| (a.1 - at.x).abs().total_cmp(&(b.1 - at.x).abs()))
        .filter(|s| (s.1 - at.x).abs() < 26.0);
    let x = near.map_or(at.x, |s| s.1);
    p.line_segment([pos2(x, y_at(j, ns - 1) - 10.0), pos2(x, foot(j))], Stroke::new(1.0, theme::TEXT3.gamma_multiply(0.7)));
    // just before the note, so its start is heard
    let to = near.map(|s| s.2 - 0.05).or_else(|| (at.x > x0 && at.x < x0 + lines[j].width()).then(|| lines[j].t(at.x - x0)));
    resp.on_hover_text_at_pointer("Press to play from here").clicked().then_some(to).flatten()
}

/// The song as a strip.
pub struct Timeline<'a> {
    pub secs: f64,
    /// each phrase, from where to where it is played
    pub phrases: &'a [(f64, f64)],
    /// the phrase on show
    pub sel: usize,
    /// the stretch that is being repeated
    pub repeat: Option<(f64, f64)>,
    /// the playhead
    pub at: f64,
}

/// Draws the timeline: the phrases as blocks, what has been played lit up to the playhead. Press or
/// drag anywhere to move the playhead there. Returns where it is being held (song seconds), and
/// whether it was let go there. `tip` says what is at a point.
pub fn timeline(ui: &mut Ui, l: &Timeline, tip: impl Fn(f64) -> String) -> Option<(f64, bool)> {
    use crate::theme;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click_and_drag());
    let p = ui.painter_at(rect.expand(8.0));
    let secs = l.secs.max(0.01);
    let x = |t: f64| rect.left() + (t.clamp(0.0, secs) / secs) as f32 * rect.width();
    let cy = rect.center().y;
    let band = |a: f32, b: f32, h: f32| Rect::from_x_y_ranges(a..=b.max(a + 1.5), cy - h..=cy + h);
    // a press right by the start of a phrase means the start of that phrase
    let t_at = |px: f32| {
        let near = l.phrases.iter().map(|s| s.0).min_by(|a, b| (x(*a) - px).abs().total_cmp(&(x(*b) - px).abs()));
        near.filter(|&s| (x(s) - px).abs() < 5.0).unwrap_or(((px - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * secs)
    };
    p.rect_filled(band(rect.left(), rect.right(), 2.5), 2.5, theme::TROUGH);
    let hover = resp.hover_pos().map(|h| t_at(h.x));
    let head = x(l.at);
    for (k, &(a, b)) in l.phrases.iter().enumerate() {
        let end = l.phrases.get(k + 1).map_or(b, |n| b.min(n.0));
        let (xa, xb) = (x(a), (x(end) - 1.5).max(x(a) + 1.5));
        let over = hover.is_some_and(|t| t >= a && t < end);
        let (done, todo) = if k == l.sel {
            (ACCENT, theme::ACCENT_TINT)
        } else if over {
            (ACCENT.gamma_multiply(0.75), theme::HOVER)
        } else {
            (ACCENT.gamma_multiply(0.45), theme::RAISED)
        };
        p.rect_filled(band(xa, xb, 6.0), 3.0, todo);
        if head > xa {
            p.rect_filled(band(xa, xb.min(head), 6.0), 3.0, done);
        }
    }
    if let Some((a, b)) = l.repeat {
        // a bracket round what is repeated
        let r = band(x(a) - 2.0, x(b) + 1.0, 10.0);
        p.rect_stroke(r, 5.0, Stroke::new(1.5, theme::ACCENT_INK), StrokeKind::Middle);
    }
    p.circle_filled(pos2(head, cy), 7.5, BONE);
    p.circle_stroke(pos2(head, cy), 7.5, Stroke::new(2.0, ACCENT));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let held = resp.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos()).map(|h| t_at(h.x));
    let out = if resp.clicked() || resp.drag_stopped() {
        held.map(|t| (t, true))
    } else if resp.is_pointer_button_down_on() {
        held.map(|t| (t, false))
    } else {
        None
    };
    if let Some(t) = hover {
        resp.on_hover_text_at_pointer(tip(t));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run of notes, one every `step` seconds, going round three strings.
    fn run(n: usize, step: f64, w: f32) -> Vec<Mark> {
        (0..n).map(|k| Mark { t: k as f64 * step, s: k / 3 % 3, w }).collect()
    }

    fn clear(line: &Line, marks: &[Mark]) {
        for (i, a) in marks.iter().enumerate() {
            for b in &marks[i + 1..] {
                let (xa, xb) = (line.x(a.t), line.x(b.t));
                assert!(xb > xa, "in the order they are played");
                assert!(a.s != b.s || xb - xa >= a.w, "{:?} runs into {:?}: {xa} {xb}", a.t, b.t);
            }
        }
    }

    #[test]
    fn labels_never_run_into_each_other() {
        for (n, step, w) in [(8, 0.4, 30.0), (22, 0.07, 28.0), (25, 0.02, 24.0)] {
            let m = run(n, step, w);
            let line = Line::fit(&m, (-0.1, n as f64 * step), 700.0).unwrap();
            assert!((line.width() - 700.0).abs() < 1.0, "it uses the width there is: {}", line.width());
            clear(&line, &m);
        }
        assert!(Line::fit(&run(60, 0.08, 28.0), (-0.1, 5.0), 700.0).is_none(), "too many for one line");
    }

    #[test]
    fn where_there_is_room_time_runs_evenly() {
        let line = Line::fit(&run(8, 0.4, 24.0), (0.0, 3.2), 640.0).unwrap();
        for k in 1..8 {
            let t = 0.4 * k as f64;
            assert!((line.x(t) - 200.0 * t as f32).abs() < 10.0, "at {t}: {}", line.x(t));
        }
        // and a place on the tab is the time it stands for
        for t in [0.1, 1.0, 1.23, 3.0] {
            assert!((line.t(line.x(t)) - t).abs() < 1e-3);
        }
    }

    #[test]
    fn notes_struck_together_stand_together() {
        let m = [Mark { t: 1.0, s: 0, w: 20.0 }, Mark { t: 1.005, s: 1, w: 30.0 }, Mark { t: 1.5, s: 1, w: 20.0 }];
        let line = Line::fit(&m, (0.9, 2.0), 300.0).unwrap();
        assert!((line.x(1.0) - line.x(1.005)).abs() < 2.0);
        clear(&line, &[m[1], m[2]]);
    }

    #[test]
    fn a_long_phrase_breaks_at_a_bar_line_near_the_middle() {
        let m = run(48, 0.125, 20.0);
        assert_eq!(breaks(&m, 2, &[0.0, 2.0, 4.0]), [0, 24], "no bar line close enough");
        assert_eq!(breaks(&m, 2, &[0.0, 1.0, 2.75, 5.0]), [0, 22]);
        assert_eq!(breaks(&m, 1, &[]), [0]);
        // every note is on one line or another, even when there are fewer notes than lines
        let few = breaks(&run(2, 0.5, 20.0), 4, &[]);
        assert!(few.windows(2).all(|w| w[0] <= w[1]) && few.len() == 4, "{few:?}");
    }
}
