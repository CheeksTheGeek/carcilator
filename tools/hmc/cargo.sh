#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# cargo with the hmc / opencapi lane's environment: private target dir and scratch dir, release builds without debug info, 4 jobs, cores 1-15,17-31.
# Usage: tools/hmc/cargo.sh <cargo args...>
export PATH=/root/.cargo/bin:$PATH
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/hmc-ocapi}
export CARGO_PROFILE_RELEASE_DEBUG=${CARGO_PROFILE_RELEASE_DEBUG:-0}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hmc-ocapi/tmp}
mkdir -p "$TMPDIR"
cd "$(dirname "$0")/../.." || exit 1
exec taskset -c "${CPUS:-1-15,17-31}" cargo "$@"
