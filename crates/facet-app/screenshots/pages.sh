#!/bin/sh
# Screenshots of the Modes and Tuning pages from fixtures, at the Surface Laptop's size (1504x1003 points).
# Usage: crates/facet-app/screenshots/pages.sh [prefix]     (run from the repository root; default prefix 4x-)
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
    env HOME="$work" FACET_NOW_MS=1797280003000 FACET_WINDOW=1504x1003 FACET_SCALE=1 FACET_STATUS="$work/status-healthy.json" \
        FACET_SYSROOT="$fx/sysroot" "$@" FACET_SHOT="$out/$prefix$name.png" "$bin"
}

shot modes-click            FACET_PAGE=modes FACET_SELECT=click
shot modes-click-buttons    FACET_PAGE=modes FACET_SELECT=click FACET_SCROLL=640
shot modes-click-top-button FACET_PAGE=modes FACET_SELECT=click FACET_SCROLL=1500
shot modes-nav              FACET_PAGE=modes FACET_SELECT=nav
shot modes-nav-buttons      FACET_PAGE=modes FACET_SELECT=nav FACET_SCROLL=640
shot modes-nav-top-button   FACET_PAGE=modes FACET_SELECT=nav FACET_SCROLL=1500
shot modes-bad-keys         FACET_PAGE=modes FACET_SELECT=click FACET_SCROLL=1060 FACET_SHOT_EDIT=bindings
shot tuning                 FACET_PAGE=tuning
shot tuning-tip-feel        FACET_PAGE=tuning FACET_SCROLL=420
shot tuning-unsaved         FACET_PAGE=tuning FACET_SCROLL=420 FACET_SHOT_EDIT=tuning
shot status-config-error    FACET_PAGE=modes FACET_STATUS="$work/status-config-error.json"
shot status-stale           FACET_PAGE=modes FACET_STATUS="$work/status-stale.json"
