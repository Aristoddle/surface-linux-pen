# Fixtures from joe-surface (2026-12-14, facetd cb83d7d running live)

- `status.json`: copied from `/run/facet/status.json` (owner root, mode 0644, directory 0755: readable by Joe's user).
- `facet.toml`: `~/.config/facet/facet.toml` as installed (= `facetd --print-default-config`).

Display: Surface Laptop 1 panel, 13.5", 2256x1504 @ 60 Hz, GNOME logical scale 1.0 and text scale 1.0
(about 201 px per inch). GNOME does no scaling, so the app must scale itself: egui `pixels_per_point` around 1.5
gives physical sizes close to a 1x laptop. Touch and pen targets: at least 44 logical px at that scale.
