//! Facet settings app. All logic lives in `paths`, `service`, `edit`, `store` and `system` (unit-tested, no UI);
//! `theme` and `ui` only render.

mod edit;
mod paths;
mod service;
mod store;
mod system;
mod theme;
mod ui;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let shot = paths::os_env("FACET_SHOT").filter(|s| !s.is_empty());
    let viewport = egui::ViewportBuilder::default()
        .with_title("Facet")
        .with_app_id("dev.lanzone.facet")
        .with_inner_size([1100.0, 800.0])
        .with_min_inner_size([760.0, 560.0])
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
            Ok(Box::new(ui::App::from_env(shot.map(Into::into))))
        }),
    )
}
