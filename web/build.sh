#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked --target wasm32-wasip1
cp "${CARGO_TARGET_DIR:-target}/wasm32-wasip1/release/bookconv.wasm" web/public/
