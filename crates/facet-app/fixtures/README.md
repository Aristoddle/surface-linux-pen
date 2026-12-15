# Fixtures captured from a running facetd (2026-12-14)

Captured on a Surface Laptop 1 from an early facetd build, before the Click/Nav mapping. They hold the old Ink/Zoom
modes on purpose: a test (`live_surface_fixtures_parse_through_facet_core` in `src/service.rs`) checks that files
written by a real service still parse through the current contract.

- `status.json`: copied from `/run/facet/status.json` (owner root, mode 0644, directory 0755). The home directory in
  `config_path` is replaced with `/home/user`.
- `facet.toml`: `~/.config/facet/facet.toml` as installed then (that build's `facetd --print-default-config`).

Display: Surface Laptop 1 panel, 13.5", 2256x1504 at 60 Hz, GNOME logical scale 1.0 and text scale 1.0
(about 201 px per inch). GNOME does no scaling there, so the app scales itself: egui `pixels_per_point` around 1.5
gives physical sizes close to a 1x laptop. Touch and pen targets: at least 44 logical px at that scale.
