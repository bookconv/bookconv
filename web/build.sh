#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
# Keep this computer's folder names out of the published file. RUSTFLAGS
# replaces the flags in .cargo/config.toml, so the stack size is repeated here.
RUSTFLAGS="-C link-arg=-zstack-size=67108864 --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/bookconv" \
  cargo build --release --locked --target wasm32-wasip1
cp "${CARGO_TARGET_DIR:-target}/wasm32-wasip1/release/bookconv.wasm" web/public/
