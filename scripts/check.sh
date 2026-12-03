#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked
