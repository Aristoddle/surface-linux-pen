//! The bindings editor: one gesture, any mix of the four actions a `Trigger` can hold. Rendering only: every
//! change goes through `edit::Gesture`, and a chord is judged by `edit::keys_problem` (facet-core's parser).

use super::*;
use crate::edit::{KEY_PRESETS, OPEN_TARGETS};
use eframe::egui::{vec2, Align2};

const LABEL_W: f32 = 132.0;

/// What the editor needs to know about the mode being edited and its neighbours.
pub(super) struct Binding<'a> {
    pub mode_name: &'a str,
    pub is_default: bool,
    pub default_label: &'a str,
    /// (name, label) of every mode, for the goto picker.
    pub labels: &'a [(String, String)],
}

/// One labelled row: the action's name on the left, its controls wrapping on the right.
fn action_row(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(LABEL_W, TARGET), Sense::hover());
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, title, FontId::proportional(SIZE_BODY), TEXT_2);
        ui.horizontal_wrapped(add);
    });
}

pub(super) fn binding_editor(ui: &mut egui::Ui, mode: &mut Mode, g: Gesture, cx: &Binding) {
    let label_of = |n: &str| cx.labels.iter().find(|(name, _)| name == n).map(|(_, l)| l.clone()).unwrap_or_else(|| n.to_string());
    ui.add_space(4.0);
    text_row(ui, |ui| {
        ui.label(RichText::new(g.title()).strong());
        ui.label(meta(format!("\u{00B7}  {}", edit::describe(g.trigger(mode), label_of))));
    });
    if g == Gesture::Hold && !cx.is_default && g.trigger(mode).is_none() {
        text_row(ui, |ui| {
            dot(ui, ACCENT);
            ui.label(meta(format!("Unbound here, so a hold returns to {}: there is always a way back.", cx.default_label)));
        });
    }

    action_row(ui, "Switch mode", |ui| {
        let current = g.goto(mode).map(str::to_string);
        if chip(ui, current.is_none(), "No").clicked() {
            g.set_goto(mode, None);
        }
        for (n, label) in cx.labels {
            let text = if n == cx.mode_name { format!("{label} (this mode)") } else { label.clone() };
            if chip(ui, current.as_deref() == Some(n.as_str()), &text).clicked() {
                g.set_goto(mode, Some(n));
            }
        }
        // Only a hand-edited file gets here: show it rather than hide it.
        if let Some(c) = current.filter(|c| !cx.labels.iter().any(|(n, _)| n == c)) {
            chip(ui, true, &format!("\u{201C}{c}\u{201D}"));
            ui.label(RichText::new("names no mode").color(DANGER));
        }
    });

    let mut keys = g.keys(mode).unwrap_or_default().to_string();
    let problem = (!keys.is_empty()).then(|| edit::keys_problem(&keys)).flatten();
    action_row(ui, "Press keys", |ui| {
        let changed = ui.push_id((cx.mode_name, g.key(), "keys"), |ui| text_field(ui, &mut keys, "none, e.g. ctrl+shift+s")).inner.changed();
        if changed {
            g.set_keys(mode, &keys);
        }
        for preset in KEY_PRESETS {
            if chip(ui, keys == preset, preset).clicked() {
                g.set_keys(mode, if keys == preset { "" } else { preset });
            }
        }
    });
    if let Some(p) = problem {
        text_row(ui, |ui| {
            ui.add_space(LABEL_W + ui.spacing().item_spacing.x);
            ui.label(RichText::new(p).color(DANGER));
        });
    }

    let mut run = g.run(mode).unwrap_or_default().to_string();
    action_row(ui, "Run a command", |ui| {
        let changed = ui.push_id((cx.mode_name, g.key(), "run"), |ui| text_field(ui, &mut run, "none, e.g. flatpak run org.example.App")).inner.changed();
        if changed {
            g.set_run(mode, &run);
        }
        ui.label(meta("Runs as you, by facet-session."));
    });

    action_row(ui, "Open", |ui| {
        let current = g.open(mode).map(str::to_string);
        if chip(ui, current.is_none(), "No").clicked() {
            g.set_open(mode, None);
        }
        for (value, name) in OPEN_TARGETS {
            if chip(ui, current.as_deref() == Some(value), name).clicked() {
                g.set_open(mode, Some(value));
            }
        }
        if let Some(c) = current.filter(|c| !OPEN_TARGETS.iter().any(|(v, _)| v == c)) {
            chip(ui, true, &format!("\u{201C}{c}\u{201D}"));
            ui.label(meta("facet-session does not know this window."));
        }
    });
}
