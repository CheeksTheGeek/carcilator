#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Rust-level tests of the PG194 family: crates/axipcie3 (rules, model, monitor, fault isolation; with and without the `fault` feature) and the bridge engine
# crates/xdma-carc (bridge tests on the axipcie3 rules) and crates/xdma-carc's Gen3 interrupt interface, then clippy.
# Usage: tools/axipcie3/test.sh      Env: CARGO_TARGET_DIR (outside the repository), CPUS
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
export PATH=/root/.cargo/bin:$PATH
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/axipcie3-cargo}
CPUS=${CPUS:-1-2}
cd "$HERE"
taskset -c "$CPUS" cargo test --release -p axipcie3
taskset -c "$CPUS" cargo clippy --release -p axipcie3 --all-targets -- -D warnings
"$HERE/tools/xdma/test.sh"
