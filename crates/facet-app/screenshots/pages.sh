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
