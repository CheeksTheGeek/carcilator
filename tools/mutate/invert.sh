#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# "Invert the guard" mutants of the report sites of a bus-family checker (tools/mutate/invert.py): one source edit and one build per mutant,
# so it runs in two private copies of the tree (two workers, two cargo target dirs); the repository itself is never edited.
# A mutant is killed when any test binary of CRATES fails (stage 1 = the *_rules / unit binaries, then the others, the slow ones last).
#
#   tools/mutate/invert.sh <crate> <out.tsv> [cores for the two workers, default "1 2"]
#   Env: SCRATCH (default /mnt/bulk/carc-scratch-models/mutbus/inv), TARGET_PREFIX (default /mnt/bulk/carc-target/mutbus-inv), CRATES, BIN_TIMEOUT.
#   Output: label, site, status (killed | killed-stage2 | survived | build-failed | hang), killing tests; skipped (not invertible) sites are
#   listed with their reason.
set -u
CRATE=${1:?crate}
OUT=${2:?out}
CORES=${3:-"1 2"}
HERE=$(cd "$(dirname "$0")/../.." && pwd)
SCRATCH=${SCRATCH:-/mnt/bulk/carc-scratch-models/mutbus/inv}
TARGET_PREFIX=${TARGET_PREFIX:-/mnt/bulk/carc-target/mutbus-inv}
BIN_TIMEOUT=${BIN_TIMEOUT:-900}
if [ -z "${CRATES:-}" ]; then
  case $CRATE in amba) CRATES="amba wishbone avalon tilelink" ;; *) CRATES=$CRATE ;; esac
fi
STAGE1=${STAGE1:-'_rules$|^(amba|wishbone|avalon|tilelink)$'}
SLOW=${SLOW:-'^(ace_pins|chi_pins|ace_system|chi_system)$'}
mkdir -p "$SCRATCH"
LIST=$OUT.sites
python3 -I "$HERE/tools/mutate/invert.py" list "$CRATE" >"$LIST"
: >"$OUT"
grep -v '|inv|' "$LIST" | awk -F'|' '{printf "%s:%s\tskipped\t%s\n", $1, $2, $3}' >>"$OUT.skipped"

worker() {
  local core=$1 idx=$2 n=$3 w="$SCRATCH/w$2" i=0 line f ln st cond pkgs=() b path out k rc
  rsync -a --delete --exclude target --exclude .git --exclude .claude "$HERE/" "$w/"
  local tgt="$TARGET_PREFIX-$idx"
  for c in $CRATES; do pkgs+=(-p "$c"); done
  local src="$w/crates/$CRATE/src"
  while IFS='|' read -r f ln st cond; do
    [ "$st" = inv ] || continue
    if [ $((i % n)) != "$idx" ]; then i=$((i + 1)); continue; fi
    i=$((i + 1))
    cp "$HERE/crates/$CRATE/src/$f" "$src/$f"
    if ! python3 -I "$HERE/tools/mutate/invert.py" apply "$src" "$f" "$ln" 2>/dev/null; then echo -e "$f:$ln\tinvert\tbuild-failed\tnot applied" >>"$OUT.$idx"; continue; fi
    declare -A BIN=(); local FAST=() REST=() LAST=()
    while read -r path; do
      b=$(basename "$path"); b=${b%-*}; BIN[$b]=$path
      if [[ $b =~ $STAGE1 ]]; then FAST+=("$b"); elif [[ $b =~ $SLOW ]]; then LAST+=("$b"); else REST+=("$b"); fi
    done < <(cd "$w" && CARGO_TARGET_DIR=$tgt taskset -c "$core" cargo test -j2 "${pkgs[@]}" --release --no-run 2>&1 | sed -n 's/^ *Executable [^(]*(\(.*\))$/\1/p')
    if [ "${#BIN[@]}" -lt 2 ]; then echo -e "$f:$ln\t$cond\tbuild-failed\t" >>"$OUT.$idx"; unset BIN; continue; fi
    k=""; local status=survived
    for b in "${FAST[@]}" "${REST[@]}" "${LAST[@]}"; do
      out=$(timeout "$BIN_TIMEOUT" taskset -c "$core" "${BIN[$b]}" --test-threads=1 2>&1); rc=$?
      if [ $rc = 124 ]; then status=hang; continue; fi
      if [ $rc != 0 ]; then
        k="$b::$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | tr '\n' ' ')"
        if [[ $b =~ $STAGE1 ]]; then status=killed; else status=killed-stage2; fi
        break
      fi
    done
    echo -e "$f:$ln\t$cond\t$status\t$k" >>"$OUT.$idx"
    unset BIN
  done <"$LIST"
  cp "$HERE/crates/$CRATE/src/"* "$src/" 2>/dev/null
}

set -- $CORES
N=$#
idx=0
for c in $CORES; do : >"$OUT.$idx"; worker "$c" "$idx" "$N" & idx=$((idx + 1)); done
wait
cat "$OUT".[0-9]* "$OUT.skipped" >"$OUT"
rm -f "$OUT".[0-9]* "$OUT.skipped"
