//! What the user may do with Woodshed, and whose work it stands on: plain words first, the full
//! texts one click away and readable offline.

use crate::theme;
use eframe::egui::{self, RichText, Ui};
use woodshed_stems::credits::{self, Credit};

/// One part someone else made: what it does, who made it, what its licence means for the user.
/// `file`: its size and address, when it is about to be downloaded.
pub fn credit(ui: &mut Ui, c: &Credit, file: Option<(String, &str)>) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let size = file.as_ref().map_or(String::new(), |(s, _)| format!("  ·  {s}"));
        ui.label(theme::bold(format!("{}{size}", c.purpose), 14.5));
        ui.label(theme::meta(format!("{}, by {}.", c.name, c.makers)));
        ui.label(format!("{} licence. {}", c.licence, c.plain));
        egui::CollapsingHeader::new("Details and full licence").id_salt(c.name).show(ui, |ui| {
            ui.hyperlink_to("The makers' page", c.page);
            if let Some((_, url)) = file {
                ui.label(theme::meta(format!("Downloaded from {url}")));
            }
            text(ui, c.name, c.text);
        });
    });
    ui.add_space(6.0);
}

/// A licence text, in a box of its own. Only the lines in view are laid out: the list of
/// libraries has thousands.
fn text(ui: &mut Ui, id: &str, s: &str) {
    let lines: Vec<&str> = s.lines().collect();
    let row = ui.text_style_height(&egui::TextStyle::Monospace);
    egui::ScrollArea::both().id_salt(id).max_height(220.0).auto_shrink([false, true]).show_rows(ui, row, lines.len(), |ui, rows| {
        for l in &lines[rows] {
            ui.add(egui::Label::new(RichText::new(*l).monospace().size(11.5)).extend());
        }
    });
}

fn points(ui: &mut Ui, mark: &str, items: &[&str]) {
    for i in items {
        ui.horizontal_top(|ui| {
            ui.label(theme::bold(mark, 14.0));
            ui.add(egui::Label::new(*i).wrap());
        });
    }
}

pub fn window(ui: &mut Ui) {
    ui.label(theme::h2("Woodshed is free for you to"));
    points(ui, "✓", &credits::YOU_MAY);
    ui.add_space(8.0);
    ui.label(theme::h2("Not allowed: making money with it"));
    points(ui, "×", &credits::NOT_ALLOWED);
    ui.horizontal_wrapped(|ui| {
        ui.label("Not sure about your case? Ask on");
        ui.hyperlink_to("Woodshed's page", "https://github.com/isaacmateosv/woodshed/issues");
    });
    ui.add_space(8.0);
    ui.label(theme::h2("Your music"));
    points(ui, "–", &credits::YOUR_MUSIC);
    ui.add_space(8.0);
    ui.label(theme::meta(credits::SUMMARY_ONLY));
    egui::CollapsingHeader::new("Woodshed's licence (PolyForm Noncommercial 1.0.0)").show(ui, |ui| text(ui, "woodshed", credits::WOODSHED));
    ui.add_space(12.0);
    ui.label(theme::h2("What Woodshed may download, if you agree"));
    ui.label("Other people made these and share them freely. They keep their own licences, and their makers are not involved in Woodshed.");
    ui.add_space(6.0);
    for c in credits::DOWNLOADS {
        credit(ui, c, None);
    }
    ui.add_space(6.0);
    ui.label(theme::h2("What Woodshed is built with"));
    ui.label("Open-source libraries and fonts, inside the app. Nothing for you to do: these are their notices.");
    egui::CollapsingHeader::new("Libraries").show(ui, |ui| text(ui, "libraries", credits::LIBRARIES));
    egui::CollapsingHeader::new("Fonts and models").show(ui, |ui| text(ui, "notice", credits::NOTICE));
}
