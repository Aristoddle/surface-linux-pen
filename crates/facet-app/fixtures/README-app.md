# facet-app fixtures

Used by the unit tests and for running the app without pen hardware.

| File | What it is |
|---|---|
| `status-healthy.json` | facetd alive, in Nav mode, both devices grabbed. `written_ms` = 1797280000000. |
| `status-stale.json` | Last written 10 minutes before the test clock: the service counts as not running. |
| `status-config-error.json` | facetd alive, last reload failed (`config_error` set), top button asleep. |
| `facet-sample.toml` | The service's built-in default config (`DEFAULT_TOML` in facet-core), verbatim: Click and Nav. A test fails when it drifts. |
| `sysroot/` | A small `/sys` + `/proc` tree shaped like a Surface Laptop (values invented) for the System page. |

The status fixtures carry fixed timestamps, so pin the clock when showing them:

```sh
cp crates/facet-app/fixtures/facet-sample.toml /tmp/facet-dev.toml
FACET_NOW_MS=1797280003000 \
FACET_STATUS=crates/facet-app/fixtures/status-healthy.json \
FACET_CONFIG=/tmp/facet-dev.toml \
FACET_SYSROOT=crates/facet-app/fixtures/sysroot \
cargo run -p facet-app
```

Development switches (none are needed on the Surface):

| Variable | Effect |
|---|---|
| `FACET_STATUS` | status file to read instead of `/run/facet/status.json` |
| `FACET_CONFIG` | config file to edit instead of `~/.config/facet/facet.toml` |
| `FACET_NOW_MS` | freeze the clock used for the 15 s freshness check |
| `FACET_SYSROOT` | read the System page from this directory instead of `/`; the page labels it as fixture data |
| `FACET_PAGE` | page to open: `pen` (default), `modes` or `tuning` (both under Advanced), `system` |
| `FACET_HOTSPOT` | Pen page: open this part's panel at start: `tip`, `side`, `eraser`, `top` |
| `FACET_PEN_MODE` | Pen page: show this mode at start instead of the one the pen is in |
| `FACET_LIVE` | live feed socket to read instead of `/run/facet/live.sock` |
| `FACET_LIVE_REPLAY` | play this recording of the live feed (one `PenLive` JSON object per line, each sent at its own `t_ms`) instead of connecting |
| `FACET_FAKE_SERVICE` | show the service switch in a fixed state and run nothing: `on`, `off`, `starting`, `stopping`, `checking`, `failed[: stderr]`, `start-refused[: stderr]`, `unavailable[: reason]` |
| `FACET_SELECT` | mode to select on the Modes page |
| `FACET_SCALE` | UI scale; default 1.5 on Linux (the Surface panel runs at GNOME scale 1.0), 1.0 elsewhere |
| `FACET_WINDOW` | window size in UI points, `WxH`; `1504x1003` is the Surface panel at scale 1.5 |
| `FACET_SCROLL` | with `FACET_SHOT`: start the page scrolled down by this many px |
| `FACET_SHOT_EDIT` | with `FACET_SHOT`: apply a sample edit to the draft, to capture the unsaved state. `bindings`: a gesture with a command and a mistyped chord on the selected mode; anything else: a tuning edit |
| `FACET_SHOT_SAVE` | with `FACET_SHOT_EDIT`: also press Save, to exercise the write path end to end |
| `FACET_SHOT` | write a PNG of the window to this path after a few frames, then quit (window opens without taking focus) |

The service switch runs `systemctl` only on Linux, only outside `FACET_SHOT` runs and only without
`FACET_FAKE_SERVICE` (`control::plan`; an unknown fake word also runs nothing). The tests drive the state
machine with a fake command runner and never run `systemctl`; one test runs `/bin/sh` to check the real
runner's exit code, output and deadline handling.
`screenshots/pages.sh` regenerates every `4x-` screenshot from `facet-sample.toml`, the `status-*.json` files and
the one-line recordings in `live/panel-*.jsonl` (written by hand, not captured from a pen).
