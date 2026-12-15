//! Facet settings app. All logic lives in `paths`, `nav`, `service`, `control`, `pen`, `edit`, `store`, `system`,
//! `live`, `trainer` and `clip` (unit-tested, no UI); `theme` and `ui` only render.

mod clip;
mod control;
mod edit;
mod hero;
mod live;
mod nav;
mod paths;
mod pen;
mod service;
mod store;
mod system;
mod theme;
mod trainer;
mod ui;

use eframe::egui;

fn main() -> eframe::Result<()> {
    // `facet --clip-stats`: decode every Trainer clip once and print how long the frames took. No window.
    if std::env::args().any(|a| a == "--clip-stats") {
        print!("{}", clip::stats_report());
        return Ok(());
    }
    let shot = paths::os_env("FACET_SHOT").filter(|s| !s.is_empty());
    // Sized for a desktop at scale 1.0; `ui::App` corrects the zoom and the size once the real scale is known.
    let scale = paths::ui_scale(paths::os_env, cfg!(target_os = "linux"), 1.0);
    let [w, h] = paths::window_size(paths::os_env).unwrap_or(paths::WINDOW);
    let viewport = egui::ViewportBuilder::default()
        .with_title("Facet")
        .with_app_id("dev.facet.App")
        .with_inner_size([w * scale, h * scale])
        .with_min_inner_size([paths::WINDOW_MIN[0], paths::WINDOW_MIN[1]])
        // A screenshot run must not take focus from whatever the user is doing.
        .with_active(shot.is_none());
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    // winit on macOS activates the app at launch whatever the window asks for; switch that off for screenshot runs.
    #[cfg(target_os = "macos")]
    if shot.is_some() {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            builder.with_activate_ignoring_other_apps(false).with_activation_policy(ActivationPolicy::Accessory);
        }));
    }
    eframe::run_native(
        "Facet",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            cc.egui_ctx.set_zoom_factor(scale);
            Ok(Box::new(ui::App::from_env(shot.map(Into::into), cc.egui_ctx.clone())))
        }),
    )
}
