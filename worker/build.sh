#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo build --locked --release --target wasm32-unknown-unknown -p thq-worker
wasm-bindgen --target web --out-dir pkg --no-typescript ../target/wasm32-unknown-unknown/release/thq_worker.wasm
