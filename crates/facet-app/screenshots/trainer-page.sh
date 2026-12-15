#!/bin/bash
# Screenshot run for the Trainer page. Nothing here needs a pen or the pen service: the live feed is either a
# synthetic recording (fixtures/live/, played at its own timestamps) or a socket path that does not exist.
set -u
# Run from the repository root after `cargo build --release -p facet-app`. Output is 2x on a Retina Mac.
OUT="${1:-crates/facet-app/screenshots}"
FX=crates/facet-app/fixtures
TMP="$(mktemp -d "${TMPDIR:-/tmp}/facet-shot.XXXXXX")"
BIN=target/release/facet
shot() { # name, then VAR=value...
  local name="$1"; shift
  cp "$FX/facet.toml" "$TMP/facet.toml"
  env FACET_WINDOW=1504x1003 FACET_NOW_MS=1797282043000 FACET_STATUS="$FX/status.json" FACET_CONFIG="$TMP/facet.toml" \
      FACET_SYSROOT="$FX/sysroot" FACET_PAGE=trainer FACET_FAKE_SERVICE=on "$@" FACET_SHOT="$OUT/$name.png" "$BIN" 2>&1 | tail -1
}
# A step mid-clip: the pressure recording is part-way through its stroke (touching, pressure rising).
shot 3x-40-trainer-pressure-mid-clip FACET_TRAINER_STEP=pressure FACET_CLIP_FRAME=30 FACET_LIVE_REPLAY="$FX/live/synthetic-pressure.jsonl" FACET_SHOT_DELAY_MS=750
# A step just ticked: the tap recording has been detected and the tick is up.
shot 3x-41-trainer-tap-just-ticked FACET_TRAINER_STEP=tap FACET_CLIP_FRAME=26 FACET_LIVE_REPLAY="$FX/live/synthetic-tap.jsonl" FACET_SHOT_DELAY_MS=1300
# Feed unavailable: the socket does not exist.
shot 3x-42-trainer-feed-unavailable FACET_CLIP_FRAME=24 FACET_LIVE="$TMP/no-such-live.sock" FACET_SHOT_DELAY_MS=900
# The end summary: the full-run recording passes every step except the two skipped on arrival. Takes 32 s.
shot 3x-43-trainer-summary FACET_SHOT_SKIP=tap,top-hold FACET_LIVE_REPLAY="$FX/live/synthetic-full-run.jsonl" FACET_SHOT_DELAY_MS=32000
# One step each for the side button, the top button and zoom, and the narrow layout.
shot 3x-44-trainer-side-drag FACET_TRAINER_STEP=side-drag FACET_CLIP_FRAME=22 FACET_LIVE_REPLAY="$FX/live/synthetic-side-drag.jsonl" FACET_SHOT_DELAY_MS=800
shot 3x-45-trainer-top-hold-waiting FACET_TRAINER_STEP=top-hold FACET_CLIP_FRAME=36 FACET_LIVE_REPLAY="$FX/live/synthetic-hover.jsonl" FACET_SHOT_DELAY_MS=900
shot 3x-46-trainer-narrow-window FACET_WINDOW=800x1003 FACET_TRAINER_STEP=zoom FACET_CLIP_FRAME=50 FACET_LIVE="$TMP/no-such-live.sock" FACET_SHOT_DELAY_MS=1200
rm -rf "$TMP"
