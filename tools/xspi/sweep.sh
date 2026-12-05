#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# 20-seed sweep of the end-to-end runs: every Rust-controller config (p1_g0..g3, x4_g0, p2_g0, p2_dbl, svt_g0, svt_g2) re-run with
# +XSPI_SEED=1..20 against the binaries tools/xspi/run_all.sh built.
# Usage: tools/xspi/sweep.sh [first seed] [last seed] [config ...]
# Env: OUT_ROOT MUST be the OUT_ROOT of the build (default /mnt/bulk/carc-scratch-models/flash-xspi/out); CPUS, RUN_TIMEOUT.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
A=${1:-1}; B=${2:-20}
export OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/flash-xspi/out} SKIP_BUILD=1 SEEDS_ONLY=1
SEEDS=$(seq -s ' ' "$A" "$B")
export SEEDS
exec "$HERE/tools/xspi/run_all.sh" "${@:3}"
