#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Rule-level mutation of the usbclass checkers: tools/mutate/mutate.py on the given source files of crates/usbclass, every mutant built and
# tested in a private copy with a memory cap (a cap or timeout kill counts as killed by the driver's TIMEOUT class, reported apart).
# Usage: tools/usbclass/mutate.sh <out.tsv> <file under crates/usbclass/src> ...
# Env: MUT_ONLY (a previous out.tsv: rerun only its survivors), MUT_FILTER (a regex on the mutant id: run only those), MUT_TESTS (cargo test
#      selection, default "--lib --tests"), WORKERS (default 4), MUT_CORES (default 1-15,17-31), MUT_TIMEOUT (per mutant, default 900 s),
#      CARGO_TARGET_DIR / TMPDIR (default /mnt/bulk/carc-target/usbclass-mut, /mnt/bulk/carc-scratch-models/usbclass/mut)
# Every mutant runs under `prlimit --as=8589934592 -- timeout <MUT_TIMEOUT>`; a timeout or a memory-cap kill counts as KILLED (reason `timeout` / `cap`).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT=$1; shift
FILES=()
for f in "$@"; do FILES+=("crates/usbclass/src/$f"); done
export CARGO_PROFILE_RELEASE_DEBUG=0 PATH=/root/.cargo/bin:$PATH
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/usbclass-mut} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usbclass/mut}
export MUT_CORES=${MUT_CORES:-1-15,17-31}
mkdir -p "$TMPDIR"
cd "$HERE"
exec python3 tools/mutate/mutate.py --workers "${WORKERS:-4}" --timeout "${MUT_TIMEOUT:-900}" --cap 8589934592 --pkg usbclass --cargo-args="--release ${MUT_TESTS:---lib --tests}" --files "${FILES[@]}" --out "$OUT" ${MUT_ONLY:+--only "$MUT_ONLY"} ${MUT_FILTER:+--filter "$MUT_FILTER"}
