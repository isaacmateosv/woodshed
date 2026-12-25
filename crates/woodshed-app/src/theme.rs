//! The look: colour tokens, type, and the few building blocks every screen is made of.
//!
//! Rules the rest of the app follows:
//! - Red (`ACCENT`) is for the one main action on screen and for "this is playing now". Nothing else.
//! - A chosen option is a tinted chip (`ACCENT_TINT` behind `ACCENT_INK`), never a solid red button.
//! - Three text levels: `TEXT` to read, `TEXT2` for supporting facts, `TEXT3` for labels. All pass
//!   WCAG AA on every surface they are used on (see the test below).
//! - Content sits on cards; cards sit on the background; bars and the sidebar sit on panels.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Response, RichText, Sense, Stroke, Ui,
    epaint::text, vec2,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x15, 0x12, 0x0f);
pub const PANEL: Color32 = Color32::from_rgb(0x1c, 0x18, 0x14);
pub const TROUGH: Color32 = Color32::from_rgb(0x12, 0x10, 0x0d);
pub const CARD: Color32 = Color32::from_rgb(0x22, 0x1e, 0x1a);
pub const RAISED: Color32 = Color32::from_rgb(0x2e, 0x29, 0x23);
pub const HOVER: Color32 = Color32::from_rgb(0x3a, 0x33, 0x2c);
pub const LINE: Color32 = Color32::from_rgb(0x34, 0x2e, 0x28);
/// The rail a slider runs on.
pub const RAIL: Color32 = Color32::from_rgb(0x72, 0x68, 0x5b);
pub const TEXT: Color32 = Color32::from_rgb(0xf3, 0xed, 0xe4);
pub const TEXT2: Color32 = Color32::from_rgb(0xc4, 0xb9, 0xaa);
pub const TEXT3: Color32 = Color32::from_rgb(0x9c, 0x91, 0x82);
pub const ACCENT: Color32 = crate::draw::ACCENT;
pub const ACCENT_TINT: Color32 = Color32::from_rgb(0x4d, 0x25, 0x1f);
pub const ACCENT_INK: Color32 = Color32::from_rgb(0xff, 0xb8, 0xa8);

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Fonts and widget style, once at start.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let data = |b: &'static [u8]| Arc::new(egui::FontData::from_static(b));
    fonts.font_data.insert("inter".into(), data(include_bytes!("../assets/Inter-Regular.ttf")));
    fonts.font_data.insert("inter-semibold".into(), data(include_bytes!("../assets/Inter-SemiBold.ttf")));
    // ♭, ♯, ✓ and the arrows come from DejaVu when Inter lacks them
    fonts.font_data.insert("dejavu".into(), data(include_bytes!("../assets/DejaVuSans.ttf")));
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "inter".into());
    prop.push("dejavu".into());
    let mut bold = vec!["inter-semibold".into(), "inter".into()];
    bold.extend(fonts.families[&FontFamily::Proportional].iter().skip(1).cloned());
    fonts.families.insert(semibold(), bold);
    fonts.families.entry(FontFamily::Monospace).or_default().push("dejavu".into());
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|s| {
        use egui::TextStyle as T;
        s.text_styles = [
            (T::Small, FontId::proportional(12.0)),
            (T::Body, FontId::proportional(14.5)),
            (T::Button, FontId::proportional(14.0)),
            (T::Heading, FontId::new(22.0, semibold())),
            (T::Monospace, FontId::monospace(13.5)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 7.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.icon_width = 16.0;
        s.spacing.icon_width_inner = 9.0;
        s.spacing.icon_spacing = 8.0;
        s.spacing.slider_width = 130.0;
        s.spacing.slider_rail_height = 5.0;
        s.spacing.menu_margin = Margin::same(10);
        s.spacing.window_margin = Margin::same(18);

        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = TROUGH;
        v.faint_bg_color = CARD;
        v.weak_text_color = Some(TEXT3);
        v.hyperlink_color = ACCENT_INK;
        v.warn_fg_color = crate::draw::WARN;
        v.error_fg_color = ACCENT_INK;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(12);
        v.selection.bg_fill = ACCENT_TINT;
        v.selection.stroke = Stroke::new(1.0, ACCENT_INK);
        v.slider_trailing_fill = true;
        let r = CornerRadius::same(8);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = CARD;
        w.noninteractive.weak_bg_fill = CARD;
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        w.noninteractive.corner_radius = r;
        for (st, fill) in [(&mut w.inactive, RAISED), (&mut w.hovered, HOVER), (&mut w.active, HOVER), (&mut w.open, HOVER)] {
            st.bg_fill = fill;
            st.weak_bg_fill = fill;
            st.corner_radius = r;
            st.bg_stroke = Stroke::NONE;
            st.fg_stroke = Stroke::new(1.5, TEXT);
            st.expansion = 0.0;
        }
        w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x4a, 0x42, 0x39));
    });
}

// ------------------------------------------------------------------ type

pub fn h1(s: impl Into<String>) -> RichText {
    RichText::new(s).family(semibold()).size(30.0).color(TEXT)
}

pub fn h2(s: impl Into<String>) -> RichText {
    RichText::new(s).family(semibold()).size(16.0).color(TEXT)
}

/// A small label above a block: what the block is.
pub fn eyebrow(s: impl Into<String>) -> RichText {
    RichText::new(s.into().to_uppercase()).family(semibold()).size(11.5).color(TEXT3)
}

pub fn meta(s: impl Into<String>) -> RichText {
    RichText::new(s).size(13.5).color(TEXT2)
}

pub fn bold(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).family(semibold()).size(size).color(TEXT)
}

// ------------------------------------------------------------------ surfaces

pub fn card() -> Frame {
    Frame::new().fill(CARD).corner_radius(14).inner_margin(Margin::same(18)).stroke(Stroke::new(1.0, LINE))
}

pub fn bar(fill: Color32) -> Frame {
    Frame::new().fill(fill).inner_margin(Margin::symmetric(16, 10))
}

/// A recessed strip holding related chips, like a segmented control.
pub fn group<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(TROUGH)
        .corner_radius(10)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(add).inner
        })
        .inner
}

/// A rounded fact tag: "100 BPM".
pub fn tag(ui: &mut Ui, s: impl Into<String>) {
    Frame::new().fill(RAISED).corner_radius(20).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
        ui.label(RichText::new(s).size(12.5).color(TEXT2));
    });
}

/// A fact tag that opens a menu; gives what the menu gave.
pub fn tag_menu<R>(ui: &mut Ui, s: impl Into<String>, help: &str, menu: impl FnOnce(&mut Ui) -> Option<R>) -> Option<R> {
    let label = RichText::new(format!("{} ▾", s.into())).size(12.5).color(TEXT);
    let button = egui::Button::new(label).fill(RAISED).corner_radius(20).min_size(egui::vec2(0.0, 24.0));
    let (response, inner) = egui::containers::menu::MenuButton::from_button(button).ui(ui, menu);
    response.on_hover_text(help);
    inner.and_then(|i| i.inner)
}

// ------------------------------------------------------------------ controls

/// A row as high as a [`group`] of chips from the start, so that what stands before one is level
/// with it.
pub fn row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y + 6.0);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), add).inner
}

/// The next group in a window of settings.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(h2(title));
}

/// A line of settings: the name in a column `w` wide, then the control, which a screen reader
/// calls by that name.
pub fn setting(ui: &mut Ui, w: f32, name: &str, control: impl FnOnce(&mut Ui) -> Response) -> Response {
    ui.horizontal(|ui| {
        let size = vec2(w, ui.spacing().interact_size.y);
        let name = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(w);
            ui.label(name)
        });
        ui.visuals_mut().widgets.inactive.bg_fill = RAIL;
        control(ui).labelled_by(name.inner.id)
    })
    .inner
}

/// A box to tick, with an outline that shows it when it is empty too.
pub fn check(ui: &mut Ui, on: &mut bool, s: &str) -> Response {
    outlined(ui, *on, |ui| ui.checkbox(on, RichText::new(s).color(TEXT)))
}

/// One of several choices, of which `now` is the one that holds.
pub fn choice<T: PartialEq>(ui: &mut Ui, now: &mut T, this: T, s: &str) -> Response {
    outlined(ui, *now == this, |ui| ui.radio_value(now, this, RichText::new(s).color(TEXT)))
}

fn outlined(ui: &mut Ui, on: bool, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (st, edge) in [(&mut w.inactive, TEXT3), (&mut w.hovered, TEXT), (&mut w.active, TEXT)] {
            st.bg_fill = if on { ACCENT_TINT } else { TROUGH };
            st.bg_stroke = Stroke::new(1.0, if on { ACCENT_INK } else { edge });
            st.fg_stroke = Stroke::new(2.0, ACCENT_INK);
        }
        add(ui)
    })
    .inner
}

/// A remark on what stands above it. In a menu, where text is stretched to the full width, it
/// keeps its words together.
pub fn remark(ui: &mut Ui, s: impl Into<String>, col: Color32) {
    ui.with_layout(Layout::top_down(Align::Min), |ui| ui.label(RichText::new(s).color(col)));
}

/// The main action on screen.
pub fn primary(s: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(s.to_string()).family(semibold()).size(14.5).color(Color32::WHITE)).fill(ACCENT).corner_radius(10)
}

/// An important action that is not the main one: outlined in red.
pub fn secondary(s: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(s.to_string()).family(semibold()).size(14.0).color(ACCENT_INK))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.5, ACCENT))
        .corner_radius(10)
}

/// A chip in a [`group`]: tinted when chosen.
pub fn chip(ui: &mut Ui, on: bool, s: &str) -> Response {
    let t = if on { RichText::new(s).family(semibold()).color(ACCENT_INK) } else { RichText::new(s).color(TEXT2) };
    ui.add(egui::Button::selectable(on, t).corner_radius(8))
}

/// The signs on the round buttons.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Play,
    Pause,
    Stop,
    Back,
    Next,
}

/// A round button of the player: the red one is the main action on screen.
pub fn round_button(ui: &mut Ui, glyph: Glyph, d: f32, main: bool, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(d, 46.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let c = rect.center();
    let fill = match (enabled, main) {
        (false, _) => RAISED,
        (_, true) if resp.is_pointer_button_down_on() => Color32::from_rgb(0xc4, 0x3c, 0x32),
        (_, true) if resp.hovered() => Color32::from_rgb(0xec, 0x5e, 0x52),
        (_, true) => ACCENT,
        _ if resp.hovered() => HOVER,
        _ => RAISED,
    };
    p.circle_filled(c, d / 2.0, fill);
    let ink = match (enabled, main) {
        (false, _) => TEXT3.gamma_multiply(0.6),
        (_, true) => Color32::WHITE,
        _ => TEXT,
    };
    // a triangle pointing right (`s` = 1) or left (-1), its middle at `x`
    let tri = |x: f32, r: f32, s: f32| {
        let pts = vec![c + vec2(x - 0.55 * r * s, -r), c + vec2(x + 0.95 * r * s, 0.0), c + vec2(x - 0.55 * r * s, r)];
        p.add(egui::Shape::convex_polygon(pts, ink, Stroke::NONE));
    };
    let bar = |x: f32, w: f32, h: f32| {
        p.rect_filled(egui::Rect::from_center_size(c + vec2(x, 0.0), vec2(w, h)), 1.5, ink);
    };
    match glyph {
        Glyph::Play => tri(0.0, 9.0, 1.0),
        Glyph::Pause => {
            bar(-4.5, 4.5, 16.0);
            bar(4.5, 4.5, 16.0);
        }
        Glyph::Stop => bar(0.0, 14.0, 14.0),
        Glyph::Back => {
            bar(-5.5, 2.5, 11.0);
            tri(2.0, 5.5, -1.0);
        }
        Glyph::Next => {
            tri(-2.0, 5.5, 1.0);
            bar(5.5, 2.5, 11.0);
        }
    }
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// A row in the sidebar list: number, title, a line under it, and a difficulty meter.
pub fn list_row(ui: &mut Ui, on: bool, num: &str, title: &str, sub: &str, level: Option<u8>) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 56.0), Sense::click());
    let p = ui.painter();
    let bg = if on {
        ACCENT_TINT
    } else if resp.hovered() {
        RAISED
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(rect, 10.0, bg);
    if on {
        let r = egui::Rect::from_min_size(rect.left_top() + vec2(0.0, 12.0), vec2(3.0, rect.height() - 24.0));
        p.rect_filled(r, 2.0, ACCENT);
    }
    let c = rect.left_center() + vec2(24.0, 0.0);
    p.circle_filled(c, 13.0, if on { ACCENT } else { RAISED });
    p.text(c, Align2::CENTER_CENTER, num, FontId::new(12.5, semibold()), if on { Color32::WHITE } else { TEXT2 });
    let x = rect.left() + 48.0;
    let right = rect.right() - if level.is_some() { 44.0 } else { 10.0 };
    let line = |s: &str, size: f32, fam: FontFamily, col: Color32| {
        let mut job = text::LayoutJob::simple_singleline(s.to_string(), FontId::new(size, fam), col);
        job.wrap = text::TextWrapping::truncate_at_width((right - x).max(20.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    p.galley(egui::pos2(x, rect.top() + 10.0), line(title, 14.5, semibold(), if on { Color32::WHITE } else { TEXT }), TEXT);
    p.galley(egui::pos2(x, rect.top() + 31.0), line(sub, 12.5, FontFamily::Proportional, if on { ACCENT_INK } else { TEXT3 }), TEXT3);
    if let Some(lv) = level {
        for k in 0..5u8 {
            let h = 5.0 + 2.5 * k as f32;
            let r = egui::Rect::from_min_size(egui::pos2(rect.right() - 38.0 + 6.0 * k as f32, rect.center().y + 8.0 - h), vec2(4.0, h));
            let col = if k < lv { if on { ACCENT_INK } else { TEXT2 } } else { LINE };
            p.rect_filled(r, 1.0, col);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A card with a small title and a bulleted list.
pub fn list_card(ui: &mut Ui, title: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(eyebrow(title));
        ui.add_space(4.0);
        for s in items {
            ui.horizontal_top(|ui| {
                ui.label(RichText::new("•").color(ACCENT_INK));
                ui.add(egui::Label::new(RichText::new(s).color(TEXT2)).wrap());
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color32) -> f64 {
        let f = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn every_text_level_is_readable_on_every_surface() {
        for bg in [BG, PANEL, CARD, RAISED, TROUGH] {
            assert!(contrast(TEXT, bg) >= 7.0, "TEXT on {bg:?}");
            assert!(contrast(TEXT2, bg) >= 4.5, "TEXT2 on {bg:?}");
            assert!(contrast(TEXT3, bg) >= 4.5, "TEXT3 on {bg:?}");
        }
        assert!(contrast(ACCENT_INK, ACCENT_TINT) >= 4.5);
        assert!(contrast(Color32::WHITE, ACCENT) >= 3.0, "white on red: large, bold text only");
    }

    #[test]
    fn a_control_can_be_seen_when_it_is_off() {
        // boxes, rings and rails stand on cards: settings, menus
        assert!(contrast(TEXT3, CARD) >= 3.0, "the outline of an empty box");
        assert!(contrast(ACCENT_INK, CARD) >= 3.0, "the outline of a ticked one");
        assert!(contrast(RAIL, CARD) >= 3.0, "the rail of a slider: {}", contrast(RAIL, CARD));
    }
}
