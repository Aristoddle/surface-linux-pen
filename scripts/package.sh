#!/bin/sh
# Build the release: dist/install_facet, one self-contained program that carries all of Facet, and its .sha256.
# Build-machine paths are mapped out of the programs. Run from a source checkout.
set -eu
cd "$(dirname "$0")/.."
REAL_HOME=$(realpath "$HOME")
export RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$REAL_HOME=/build --remap-path-prefix=$(realpath "$PWD")=/facet"
cargo build --release --locked -p facetd -p facet-app
rm -rf dist && mkdir -p dist/payload
cp target/release/facetd target/release/facet dist/payload/
strip dist/payload/facetd dist/payload/facet
FACET_PAYLOAD=$(realpath dist/payload) cargo build --release --locked -p install-facet --features embed
cp target/release/install_facet dist/install_facet
strip dist/install_facet
rm -rf dist/payload
(cd dist && sha256sum install_facet > install_facet.sha256)
ls -l dist/install_facet && cat dist/install_facet.sha256
