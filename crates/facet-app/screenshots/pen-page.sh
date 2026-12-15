#!/bin/bash
# Screenshot run for the Pen page. Never runs systemctl: FACET_SHOT runs get a fixed switch (control::plan).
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
      FACET_SYSROOT="$FX/sysroot" "$@" FACET_SHOT="$OUT/$name.png" "$BIN" 2>&1 | tail -1
}
shot 2x-20-pen-idle-service-unavailable-macos
shot 2x-21-pen-tip-panel FACET_HOTSPOT=tip FACET_FAKE_SERVICE=on
shot 2x-22-pen-side-button-panel FACET_HOTSPOT=side FACET_FAKE_SERVICE=on
shot 2x-23-pen-eraser-panel FACET_HOTSPOT=eraser FACET_FAKE_SERVICE=on
shot 2x-24-pen-top-button-panel FACET_HOTSPOT=top FACET_FAKE_SERVICE=on
shot 2x-25-pen-service-on FACET_FAKE_SERVICE=on
shot 2x-26-pen-service-off FACET_FAKE_SERVICE=off FACET_STATUS="$TMP/none.json"
shot 2x-27-pen-service-failed "FACET_FAKE_SERVICE=failed: Job for facetd@joe.service failed because the control process exited with error code.
See \"systemctl status facetd@joe.service\" and \"journalctl -xeu facetd@joe.service\" for details." FACET_STATUS="$TMP/none.json"
shot 2x-28-pen-start-refused FACET_FAKE_SERVICE=start-refused FACET_STATUS="$TMP/none.json"
shot 2x-29-advanced-modes FACET_PAGE=modes FACET_FAKE_SERVICE=on
shot 2x-30-advanced-tuning FACET_PAGE=tuning FACET_FAKE_SERVICE=on
shot 2x-31-pen-unsaved-draft FACET_FAKE_SERVICE=on FACET_SHOT_EDIT=1 FACET_HOTSPOT=side
shot 2x-32-advanced-modes-zoom-top-button FACET_PAGE=modes FACET_SELECT=zoom FACET_SCROLL=420 FACET_FAKE_SERVICE=on
shot 2x-33-pen-status-stale FACET_FAKE_SERVICE=off FACET_STATUS="$FX/status-stale.json" FACET_NOW_MS=1797280003000
rm -rf "$TMP"
