#!/bin/sh
# Build a release archive: dist/facet-<version>-<arch>-linux.tar.gz with the compiled programs and install.sh.
# Builds first, with build-machine paths mapped out of the programs. Run from a source checkout.
set -eu
cd "$(dirname "$0")/.."
REAL_HOME=$(realpath "$HOME")
RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$REAL_HOME=/build --remap-path-prefix=$(realpath "$PWD")=/facet" \
    cargo build --workspace --release --locked
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
NAME=facet-$VERSION-$(uname -m)-linux
OUT=dist/$NAME
rm -rf "$OUT" && mkdir -p "$OUT/bin" "$OUT/scripts" "$OUT/gym"
cp target/release/facetd target/release/facet "$OUT/bin/"
strip "$OUT/bin/facetd" "$OUT/bin/facet"
cp scripts/facet-session.py "$OUT/scripts/"
cp gym/gym.py "$OUT/gym/"
cp -r packaging docs "$OUT/"
cp install.sh README.md LICENSE "$OUT/"
tar -C dist --owner=0 --group=0 -czf "dist/$NAME.tar.gz" "$NAME"
(cd dist && sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256")
ls -l "dist/$NAME.tar.gz" && cat "dist/$NAME.tar.gz.sha256"
