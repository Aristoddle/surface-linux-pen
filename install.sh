#!/bin/sh
# Install or remove Facet. Works from a release archive (programs in ./bin) and from a source checkout
# (after `cargo build --release`).
#
#   sudo ./install.sh                  install under /usr/local, then print how to switch it on
#   sudo ./install.sh --uninstall      remove everything this script installed (your config is kept)
#   PREFIX=/usr DESTDIR=/tmp/pkg ./install.sh      staged install, for packagers
set -eu
PREFIX=${PREFIX:-/usr/local}
DESTDIR=${DESTDIR:-}
SYSCONFDIR=${SYSCONFDIR:-/etc}
HERE=$(cd "$(dirname "$0")" && pwd)
BIN=$PREFIX/bin
UNITS=$PREFIX/lib/systemd/system
USERUNITS=$PREFIX/lib/systemd/user
APPS=$PREFIX/share/applications
FILES="$BIN/facetd $BIN/facet $BIN/facet-session $BIN/facet-gym
$UNITS/facetd@.service $USERUNITS/facet-session.service
$APPS/dev.facet.App.desktop $APPS/dev.facet.Gym.desktop
$SYSCONFDIR/polkit-1/rules.d/49-facet.rules
$SYSCONFDIR/libwacom/facet-surface-laptop.tablet $SYSCONFDIR/libwacom/facet-surface-pen.stylus"

if [ "${1:-}" = "--uninstall" ]; then
    for f in $FILES; do rm -f "$DESTDIR$f"; done
    [ -n "$DESTDIR" ] || systemctl daemon-reload 2>/dev/null || true
    echo "Facet removed. Running services keep running until stopped: sudo systemctl disable --now 'facetd@*'"
    echo "Your settings stay in ~/.config/facet."
    exit 0
fi

if [ -x "$HERE/bin/facetd" ]; then SRC=$HERE/bin; else SRC=$HERE/target/release; fi
[ -x "$SRC/facetd" ] || { echo "No built programs found. Run: cargo build --release" >&2; exit 1; }

put() { install -D -m "$1" "$2" "$DESTDIR$3"; }
templ() { mkdir -p "$(dirname "$DESTDIR$2")"; sed "s|@BINDIR@|$BIN|g" "$1" > "$DESTDIR$2"; chmod 644 "$DESTDIR$2"; }

put 755 "$SRC/facetd" "$BIN/facetd"
if [ -x "$SRC/facet" ]; then put 755 "$SRC/facet" "$BIN/facet"; else echo "note: settings app not built; skipping $BIN/facet"; fi
put 755 "$HERE/scripts/facet-session.py" "$BIN/facet-session"
put 755 "$HERE/gym/gym.py" "$BIN/facet-gym"
templ "$HERE/packaging/facetd@.service" "$UNITS/facetd@.service"
templ "$HERE/packaging/facet-session.service" "$USERUNITS/facet-session.service"
templ "$HERE/packaging/dev.facet.App.desktop" "$APPS/dev.facet.App.desktop"
templ "$HERE/packaging/dev.facet.Gym.desktop" "$APPS/dev.facet.Gym.desktop"
put 644 "$HERE/packaging/49-facet.rules" "$SYSCONFDIR/polkit-1/rules.d/49-facet.rules"
put 644 "$HERE/packaging/libwacom/facet-surface-laptop.tablet" "$SYSCONFDIR/libwacom/facet-surface-laptop.tablet"
put 644 "$HERE/packaging/libwacom/facet-surface-pen.stylus" "$SYSCONFDIR/libwacom/facet-surface-pen.stylus"

[ -n "$DESTDIR" ] && exit 0
systemctl daemon-reload 2>/dev/null || true
command -v libwacom-update-db >/dev/null 2>&1 && libwacom-update-db 2>/dev/null || true
cat <<EOF
Facet is installed under $PREFIX. Switch it on for your user:

  sudo systemctl enable --now facetd@\$USER      # the pen service
  systemctl --user enable --now facet-session    # lets pen buttons open windows and run commands
  facet                                          # the settings app

Switch it off again with: sudo systemctl disable --now facetd@\$USER   (the plain pen comes straight back)
EOF
