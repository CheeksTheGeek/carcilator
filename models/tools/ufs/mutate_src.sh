#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Source-level mutation of crates/ufs (round 2): tools/mutate/mutate.py over the whole non-test text of the given source files
# (comparison, logic, literal +/-1 and inverted-if / inverted-match-guard mutants, `--region` over each file + `--invert-regions`).
# Every mutant is built and tested in a private copy (cargo test --release --lib --tests -- --skip 20_seeds; the 20 seed tests are
# the same checks as their one-seed twins). Memory cap 8 GiB (`--cap-as 8589934592`); a cap or timeout hit is reported apart (CAPKILL).
# Usage: tools/ufs/mutate_src.sh <out.tsv> <file under crates/ufs/src> ...
# Env: MUT_CARGO (cargo test arguments, default `--release --lib --tests -- --skip 20_seeds`; a subset of the test binaries makes a first pass quicker, the survivors are rerun with all of them), MUT_ONLY (previous out.tsv: rerun its survivors), MUT_NEWONLY (previous out.tsv: run only the mutants that are not in it), MUT_FILTER (regex on mutant id), WORKERS (default 6), MUT_CORES (default
#      "1-2,3-4,5-6,7-8,9-10,11-12"), MUT_TIMEOUT (default 600), CARGO_TARGET_DIR / TMPDIR (default /mnt/bulk/carc-target/ufs2-mut, /mnt/bulk/carc-scratch-models/ufs2/mut)
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT=$1; shift
FILES=(); REGS=()
for f in "$@"; do
  p="crates/ufs/src/$f"
  n=$(grep -n '#\[cfg(test)\]' "$HERE/$p" | head -1 | cut -d: -f1 || true)
  [ -n "$n" ] || n=$(wc -l < "$HERE/$p")
  FILES+=("$p"); REGS+=(--region "$p:1-$n:${f%.rs}")
done
export CARGO_PROFILE_RELEASE_DEBUG=0 PATH=/root/.cargo/bin:$PATH
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/ufs2-mut} TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/ufs2/mut}
export MUT_CORES=${MUT_CORES:-1-2,3-4,5-6,7-8,9-10,11-12}
mkdir -p "$TMPDIR"
cd "$HERE"
exec python3 tools/mutate/mutate.py --workers "${WORKERS:-6}" --timeout "${MUT_TIMEOUT:-600}" --cap-as 8589934592 --pkg ufs \
  --cargo-args="${MUT_CARGO:---release --lib --tests -- --skip 20_seeds}" \
  --invert-regions "${REGS[@]}" --files "${FILES[@]}" --out "$OUT" ${MUT_ONLY:+--only "$MUT_ONLY"} ${MUT_NEWONLY:+--new-only "$MUT_NEWONLY"} ${MUT_FILTER:+--filter "$MUT_FILTER"}
