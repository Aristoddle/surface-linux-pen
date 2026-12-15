# art: the Trainer's pen clips

`render_pen_clips.py` builds a Surface Pen, a faint screen and the lights with Blender's Python API (no model
file, no `.blend`) and renders the ten gesture clips the Trainer page plays (eleven steps: switching back with a side
double-click reuses the switching clip). The frames are committed under
`crates/facet-app/assets/trainer/<clip>/NNN.webp` and embedded in the `facet` binary by
`crates/facet-app/build.rs`, so a normal build needs neither Blender nor this directory.

## Re-render everything

Blender 5.2 LTS, headless (never the GUI), at background priority, from the repository root:

```sh
taskpolicy -b /Applications/Blender.app/Contents/MacOS/Blender -b -P art/render_pen_clips.py -- \
  --out crates/facet-app/assets/trainer
```

On Linux drop `taskpolicy -b` (use `nice`) and call `blender`. Then rebuild the app: `build.rs` picks the
frames up again. `cargo test -p facet-app` checks every step has a clip of the right size that loops and that
all clips together stay under 25 MB.

## Arguments (after the `--`)

| Argument | Default | What it does |
|---|---|---|
| `--out DIR` | required | Gets one sub-directory per clip, frames named `000.webp`, `001.webp`, ... and `render-report.json` (frames, seconds and bytes per clip). Rendering some clips updates their entries and keeps the others. |
| `--clips a,b` | `all` | Which clips to render: `hover`, `tap`, `pressure`, `side-tap`, `side-double`, `nav-pan`, `nav-side-zoom`, `nav-eraser-zoom`, `top-double`, `top-hold`. The names are the Trainer's clip keys (`Step::clip`). |
| `--frames 0,30,59` | every frame | Render only these frame numbers. For looking at a start, an action and an end frame before a full render. |
| `--size WxH` | `720x405` | Frame size in pixels. The app draws the clip in this shape. |
| `--fps N` | `24` | Frames per second. A clip is 2.5 s (60 frames). The app plays at 24. |
| `--quality N` | `72` | Lossy WebP quality, 1 to 100. Lower it if the clips outgrow the 25 MB budget. |
| `--samples N` | `24` | EEVEE samples per frame (edge smoothness against render time). |
| `--png` | off | Write PNG instead of WebP, for viewing stills. Do not commit PNG frames. |

Rendering several clips at once is fine: run the command two or three times with different `--clips` and
different `--out` directories, then move the clip directories together.

## How it is put together

- `pose(clip, t)` is a pure function: clip name and time in seconds in, every animated value out (tip
  position and height, flip, button travel, contact ring pressure, ripples, trail dots, page lines). Nothing
  is keyframed; the renderer applies one pose per frame. To change a gesture, change its branch in `pose`.
- The pose at the end of a clip equals the pose at its start, and frame `N` (which would repeat frame 0) is
  not rendered, so the frames loop.
- Readable at a glance: a pressed button travels much further than the real one and gets a sky-blue glow and
  an expanding ring; touching the screen draws a ring whose size is the pressure; hover draws a thin ring
  under the tip; drags leave a trail; panning and zooming move or scale a few page lines; the screen's edge is lit while the
  pen is in the other mode (Nav), and lights up when a side double-click switches to it.
- Colours are the app's Midnight Ink ramp with sky blue `#5AC8FA` as the only accent. The background is
  transparent: the app draws the clip on its own canvas colour.

## Last render

See `crates/facet-app/assets/trainer/render-report.json` for per-clip numbers. `hover`, `tap`, `pressure`,
`side-tap`, `top-double` and `top-hold` are from the first full render; `side-double`, `nav-pan`,
`nav-side-zoom` and `nav-eraser-zoom` were rendered later with the same settings.
