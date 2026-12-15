#!/bin/sh
# Screenshots of every page from fixtures, at the Surface Laptop's size (1504x1003 points).
# Usage: crates/facet-app/screenshots/pages.sh [prefix]     (run from the repository root; default prefix 4x-)
# Never runs systemctl: a FACET_SHOT run gets a fixed service switch (control::plan).
# Paths under the home directory are shown as ~, so the pictures carry no user name: HOME is a scratch directory.
set -eu
prefix=${1:-4x-}
out=crates/facet-app/screenshots
fx=crates/facet-app/fixtures
bin=target/release/facet
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/.config/facet"
cfg="$work/.config/facet/facet.toml"
# The status fixtures name the config the service reads; point that at the file this run edits.
for f in healthy stale config-error; do
    sed "s|/home/user/.config/facet/facet.toml|$cfg|" "$fx/status-$f.json" > "$work/status-$f.json"
done

shot() { # name, then VAR=value ...
    name=$1; shift
    cp "$fx/facet-sample.toml" "$cfg"
    env HOME="$work" USER=user FACET_NOW_MS=1797280003000 FACET_WINDOW=1504x1003 FACET_SCALE=1 FACET_STATUS="$work/status-healthy.json" \
        FACET_SYSROOT="$fx/sysroot" FACET_FAKE_SERVICE=on "$@" FACET_SHOT="$out/$prefix$name.png" "$bin"
}

# The pen panel: no feed, then lit from one-line recordings of the live feed.
shot pen-no-feed
shot pen-click-drawing        FACET_LIVE_REPLAY="$fx/live/panel-click-drawing.jsonl"
shot pen-nav-side-zoom        FACET_LIVE_REPLAY="$fx/live/panel-nav-side-zoom.jsonl"
shot pen-nav-eraser           FACET_LIVE_REPLAY="$fx/live/panel-nav-eraser.jsonl"
shot pen-picked-click-in-nav  FACET_LIVE_REPLAY="$fx/live/panel-nav-side-zoom.jsonl" FACET_PEN_MODE=click
shot pen-tip-click            FACET_HOTSPOT=tip FACET_PEN_MODE=click
shot pen-tip-nav              FACET_HOTSPOT=tip FACET_PEN_MODE=nav
shot pen-side-click           FACET_HOTSPOT=side FACET_PEN_MODE=click
shot pen-side-nav             FACET_HOTSPOT=side FACET_PEN_MODE=nav FACET_LIVE_REPLAY="$fx/live/panel-nav-side-zoom.jsonl"
shot pen-eraser-nav           FACET_HOTSPOT=eraser FACET_PEN_MODE=nav
shot pen-top-click            FACET_HOTSPOT=top FACET_PEN_MODE=click
shot pen-top-click-scrolled   FACET_HOTSPOT=top FACET_PEN_MODE=click FACET_SCROLL=700
shot pen-top-asleep-nav       FACET_HOTSPOT=top FACET_LIVE_REPLAY="$fx/live/panel-nav-side-zoom.jsonl" FACET_SCROLL=330
shot pen-top-bad-keys         FACET_HOTSPOT=top FACET_PEN_MODE=click FACET_SHOT_EDIT=bindings FACET_SCROLL=330
shot pen-service-off          FACET_FAKE_SERVICE=off FACET_STATUS="$work/none.json"
shot pen-service-failed       "FACET_FAKE_SERVICE=failed: Job for facetd@user.service failed because the control process exited with error code." FACET_STATUS="$work/none.json"
shot pen-status-stale         FACET_FAKE_SERVICE=off FACET_STATUS="$work/status-stale.json"
shot pen-status-config-error  FACET_STATUS="$work/status-config-error.json"

# Advanced: every mode in one list, and tuning.
shot modes-click              FACET_PAGE=modes FACET_SELECT=click
shot modes-click-buttons      FACET_PAGE=modes FACET_SELECT=click FACET_SCROLL=640
shot modes-click-top-button   FACET_PAGE=modes FACET_SELECT=click FACET_SCROLL=1500
shot modes-nav                FACET_PAGE=modes FACET_SELECT=nav
shot modes-nav-buttons        FACET_PAGE=modes FACET_SELECT=nav FACET_SCROLL=640
shot modes-nav-top-button     FACET_PAGE=modes FACET_SELECT=nav FACET_SCROLL=1500
shot modes-bad-keys           FACET_PAGE=modes FACET_SELECT=click FACET_SCROLL=1060 FACET_SHOT_EDIT=bindings
shot tuning                   FACET_PAGE=tuning
shot tuning-tip-feel          FACET_PAGE=tuning FACET_SCROLL=420
shot tuning-unsaved           FACET_PAGE=tuning FACET_SCROLL=420 FACET_SHOT_EDIT=tuning

# The Trainer: no pen and no service are needed. The feed is a synthetic recording (fixtures/live/, played at its
# own timestamps) or the default socket, which does not exist here. FACET_CLIP_FRAME holds the clip still.
tr() { name=$1; shift; shot "trainer-$name" FACET_PAGE=trainer "$@"; }
tr feed-unavailable         FACET_CLIP_FRAME=24 FACET_SHOT_DELAY_MS=900
tr pressure-mid-stroke      FACET_TRAINER_STEP=pressure FACET_CLIP_FRAME=30 FACET_LIVE_REPLAY="$fx/live/synthetic-pressure.jsonl" FACET_SHOT_DELAY_MS=750
tr tap-just-ticked          FACET_TRAINER_STEP=tap FACET_CLIP_FRAME=26 FACET_LIVE_REPLAY="$fx/live/synthetic-tap.jsonl" FACET_SHOT_DELAY_MS=1300
tr side-double              FACET_TRAINER_STEP=side-double FACET_CLIP_FRAME=26 FACET_LIVE_REPLAY="$fx/live/synthetic-side-double.jsonl" FACET_SHOT_DELAY_MS=650
tr side-double-ticked       FACET_TRAINER_STEP=side-double FACET_CLIP_FRAME=34 FACET_LIVE_REPLAY="$fx/live/synthetic-side-double.jsonl" FACET_SHOT_DELAY_MS=1500
tr nav-pan-wrong-mode       FACET_TRAINER_STEP=nav-pan FACET_CLIP_FRAME=26 FACET_LIVE_REPLAY="$fx/live/synthetic-hover.jsonl" FACET_SHOT_DELAY_MS=700
tr nav-pan                  FACET_TRAINER_STEP=nav-pan FACET_CLIP_FRAME=26 FACET_LIVE_REPLAY="$fx/live/synthetic-nav-pan.jsonl" FACET_SHOT_DELAY_MS=600
tr nav-side-zoom            FACET_TRAINER_STEP=nav-side-zoom FACET_CLIP_FRAME=34 FACET_LIVE_REPLAY="$fx/live/synthetic-nav-side-zoom.jsonl" FACET_SHOT_DELAY_MS=800
tr nav-eraser-zoom          FACET_TRAINER_STEP=nav-eraser-zoom FACET_CLIP_FRAME=34 FACET_LIVE_REPLAY="$fx/live/synthetic-nav-eraser-zoom.jsonl" FACET_SHOT_DELAY_MS=650
tr side-double-back-ticked  FACET_TRAINER_STEP=side-double-back FACET_CLIP_FRAME=34 FACET_LIVE_REPLAY="$fx/live/synthetic-side-double-back.jsonl" FACET_SHOT_DELAY_MS=1500
tr top-double-ticked        FACET_TRAINER_STEP=top-double FACET_CLIP_FRAME=30 FACET_LIVE_REPLAY="$fx/live/synthetic-top-double.jsonl" FACET_SHOT_DELAY_MS=1200
tr top-hold-asleep          FACET_TRAINER_STEP=top-hold FACET_CLIP_FRAME=36 FACET_LIVE_REPLAY="$fx/live/panel-nav-side-zoom.jsonl" FACET_SHOT_DELAY_MS=700
tr narrow-window            FACET_WINDOW=800x1003 FACET_TRAINER_STEP=nav-side-zoom FACET_CLIP_FRAME=34 FACET_SHOT_DELAY_MS=900
# The end summary: the full-run recording passes every step except the two skipped on arrival. Takes 31 s.
tr summary                  FACET_SHOT_SKIP=tap,top-hold FACET_LIVE_REPLAY="$fx/live/synthetic-full-run.jsonl" FACET_SHOT_DELAY_MS=31000
