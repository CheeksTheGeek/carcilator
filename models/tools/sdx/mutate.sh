#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the sdx rule checkers (crates/sdx/src/mutation.rs, cargo feature `sdx-mutation`). For every target of mutation-targets.txt (a numeric
# limit: +1 and -1 in its own unit; a rule: switched off) it runs the sdx tests with SDX_MUTATE set and records killed / survived / na (the target was never
# evaluated: the marker file was not written). Every mutant run is bounded: `prlimit --as=8589934592 -- timeout <s>`.
#   stage 1: the negatives and clean twins (STAGE1, default "phys_rules sx sdio_rules uhs2_rules sdhci_rules"); stage 2: the exact-limit tests and whole-stack scenarios (STAGE2).
#
#   tools/sdx/mutate.sh <out.tsv> [targets.txt] [worker core list]
#   CARGO_TARGET_DIR must point outside the repository. Output: label, spec:delta, status, killed-by.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=$(realpath "${1:?out file}")
TARGETS=${2:-$HERE/mutation-targets.txt}
CORES=${3:-"1 2 3 4 5 6"}
STAGE1=${STAGE1:-"phys_rules sx sdio_rules uhs2_rules sdhci_rules sdio_spi sdhci_v4 spi_bit"}
STAGE2=${STAGE2:-"phys_bounds sdio_bounds uhs2_bounds sdhci_bounds sdhci_auto uhs2_tables sdx"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"

cd "$HERE/../../crates/sdx" || exit 1
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(taskset -c "${BUILD_CORES:-1-15,17-31}" cargo test -j4 --release --features sdx-mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
for b in $STAGE1 $STAGE2; do [ -n "${BIN[$b]:-}" ] || { echo "no test binary $b"; exit 1; }; done

MARK=$OUT.mark
run() { # run <core> <spec> <binary-name>: prints the failing test names, prefixed with the binary name
  local core=$1 spec=$2 b=$3 out rc
  out=$(SDX_MUTATE="$spec" SDX_MUTATE_MARK="$MARK.$core" prlimit --as=8589934592 -- timeout "${MUT_TIMEOUT:-120}" taskset -c "$core" "${BIN[$b]}" --test-threads=1 2>&1)
  rc=$?
  if grep -q '\.\.\. FAILED' <<<"$out"; then
    grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | sed "s/^/$b::/"
  elif [ $rc != 0 ]; then
    echo "$b::exit$rc"
  fi
}

one() {
  local core=$1 label=$2 full=$3 k b
  rm -f "$MARK.$core"
  k=$( for b in $STAGE1; do run "$core" "$full" "$b"; done | tr '\n' ' ')
  if [ -n "$k" ]; then echo -e "$label\t$full\tkilled\t$k"; return; fi
  k=$( for b in $STAGE2; do run "$core" "$full" "$b"; done | tr '\n' ' ')
  if [ -n "$k" ]; then echo -e "$label\t$full\tkilled-stage2\t$k"; return; fi
  if [ -e "$MARK.$core" ]; then echo -e "$label\t$full\tsurvived\t"; else echo -e "$label\t$full\tna\t"; fi
}

worker() {
  local core=$1 idx=$2 n=$3 i=0 delta deltas full label spec
  while IFS='|' read -r label spec; do
    case $label in '#'*|'') continue ;; esac
    case $spec in
      lim:*) deltas="+1 -1" ;;
      *) deltas="0" ;;
    esac
    for delta in $deltas; do
      full=$spec; [ "${spec%%:*}" = lim ] && full="$spec:$delta"
      if [ $((i % n)) = "$idx" ]; then one "$core" "$label" "$full" >>"$OUT.$idx"; fi
      i=$((i + 1))
    done
  done <"$TARGETS"
}

set -- $CORES
N=$#
: >"$OUT"
idx=0
for c in $CORES; do : >"$OUT.$idx"; worker "$c" "$idx" "$N" & idx=$((idx + 1)); done
wait
cat "$OUT".[0-9]* >"$OUT"
rm -f "$OUT".[0-9]* "$MARK".*
