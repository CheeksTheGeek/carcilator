#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# cargo with the usbclass lane's environment: private target dir, scratch TMPDIR, release without debug info, taskset, memory cap
# and a time bound. Usage: tools/usbclass/cg.sh <cargo args>
# Env: CPUS (default 1-15,17-31), CG_TIMEOUT (default 1800 s), CG_AS (address-space cap in bytes, default 8 GiB).
set -eu
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/usbclass}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usbclass/tmp}
export CARGO_PROFILE_RELEASE_DEBUG=0
export PATH=/root/.cargo/bin:$PATH
mkdir -p "$TMPDIR"
exec taskset -c "${CPUS:-1-15,17-31}" prlimit --as="${CG_AS:-8589934592}" -- timeout "${CG_TIMEOUT:-1800}" cargo "$@"
