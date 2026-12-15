//! The bindings editor: one gesture, one plain list of what it can do. Rows toggle on their own because a
//! `Trigger` can hold keys, a command, a window and a mode switch together; "Nothing" clears all. Rendering only:
//! the rows and what a tap does come from `pen::Action`, every change goes through `edit::Gesture`, and a chord is
//! judged by `edit::keys_problem` (facet-core's parser).

use super::*;
use crate::edit::KEY_PRESETS;
use crate::pen::{action_list, Action};
use eframe::egui::{pos2, vec2, Align2, Rect};

/// Width of the bar on the left of a row that is on.
const BAR_W: f32 = 4.0;
/// How far a row's text and its open field stand in from the list's left edge.
const INDENT: f32 = 20.0;

/// What the editor needs to know about the mode being edited and its neighbours.
pub(super) struct Binding<'a> {
    pub mode_name: &'a str,
    pub is_default: bool,
    pub default_label: &'a str,
    /// (name, label) of every mode, for the Switch rows.
    pub labels: &'a [(String, String)],
}

/// One row of the list: full width, 44 px tall, a cyan bar and a check when on. Returns true when tapped.
fn action_row(ui: &mut egui::Ui, on: bool, open: bool, title: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), TARGET), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, title));
    let p = ui.painter();
    if response.hovered() {
        p.rect_filled(rect, R_CONTROL, ELEVATED);
    }
    if on {
        p.rect_filled(Rect::from_min_size(rect.min, vec2(BAR_W, rect.height())), 0.0, ACCENT);
        p.text(pos2(rect.right() - SP_MD, rect.center().y), Align2::RIGHT_CENTER, "\u{2714}", FontId::proportional(SIZE_BODY), ACCENT);
    } else if open {
        // A field that is open but still empty: the row is not on yet.
        p.rect_filled(Rect::from_min_size(rect.min, vec2(BAR_W, rect.height())), 0.0, SEPARATOR);
    }
    p.text(pos2(rect.left() + INDENT, rect.center().y), Align2::LEFT_CENTER, title, FontId::proportional(SIZE_BODY), if on { TEXT } else { TEXT_2 });
    response.clicked()
}

/// Under an open row: its field, indented to the row's text.
fn under_row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.add_space(INDENT - ui.spacing().item_spacing.x);
        ui.vertical(add).inner
    })
    .inner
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

    let modes: Vec<String> = cx.labels.iter().map(|(n, _)| n.clone()).collect();
    // Which text rows were opened by a tap and are still open, kept while the panel is up.
    let open_id = egui::Id::new(("binding-open", cx.mode_name, g.key()));
    let mut opened: [bool; 2] = ui.data(|d| d.get_temp(open_id)).unwrap_or_default();
    let mut tapped: Option<Action> = None;

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for a in action_list(g, mode, &modes) {
            let on = a.on(g, mode);
            let slot = a.field();
            // A text row stays open while it is on, and once tapped open until it is tapped again.
            let open = slot.is_some_and(|i| on || opened[i]);
            if action_row(ui, on, open, &a.title(cx.mode_name, label_of)) {
                tapped = Some(a.clone());
            }
            if let Some(i) = slot.filter(|_| open) {
                opened[i] = true;
                ui.add_space(4.0);
                under_row(ui, |ui| if i == 0 { keys_field(ui, mode, g, cx) } else { run_field(ui, mode, g, cx) });
                ui.add_space(SP_MD);
            }
            if let Action::Goto(n) = &a {
                if !modes.contains(n) {
                    under_row(ui, |ui| ui.label(RichText::new("This names no mode.").color(DANGER)));
                }
            }
            if let Action::Open(v) = &a {
                if !edit::OPEN_TARGETS.iter().any(|(o, _)| o == v) {
                    under_row(ui, |ui| ui.label(meta("facet-session does not know this window.")));
                }
            }
        }
    });

    if let Some(a) = tapped {
        // Tapping an open text row closes it (and clears it); tapping a closed one opens it.
        let was_open = a.field().is_some_and(|i| opened[i] || a.on(g, mode));
        a.tap(g, mode);
        if a == Action::Nothing {
            opened = [false, false];
        } else if let Some(i) = a.field() {
            opened[i] = !was_open;
        }
    }
    ui.data_mut(|d| d.insert_temp(open_id, opened));
}

/// The chord field, the preset chips and, when the text is not a chord, why.
fn keys_field(ui: &mut egui::Ui, mode: &mut Mode, g: Gesture, cx: &Binding) {
    let mut keys = g.keys(mode).unwrap_or_default().to_string();
    let problem = (!keys.is_empty()).then(|| edit::keys_problem(&keys)).flatten();
    if ui.push_id((cx.mode_name, g.key(), "keys"), |ui| text_field(ui, &mut keys, "e.g. ctrl+shift+s")).inner.changed() {
        g.set_keys(mode, &keys);
    }
    if let Some(p) = problem {
        ui.label(RichText::new(p).color(DANGER));
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for preset in KEY_PRESETS {
            if chip(ui, keys == preset, preset).clicked() {
                g.set_keys(mode, if keys == preset { "" } else { preset });
            }
        }
    });
}

fn run_field(ui: &mut egui::Ui, mode: &mut Mode, g: Gesture, cx: &Binding) {
    let mut run = g.run(mode).unwrap_or_default().to_string();
    if ui.push_id((cx.mode_name, g.key(), "run"), |ui| text_field(ui, &mut run, "e.g. flatpak run org.example.App")).inner.changed() {
        g.set_run(mode, &run);
    }
    ui.label(meta("Runs as you, by facet-session."));
}
