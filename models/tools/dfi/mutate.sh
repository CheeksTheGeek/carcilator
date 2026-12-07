#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the DFI 6.0.1 checker (crates/dfi/src/mutation.rs): every limit in `TARGETS` offset by +1 and -1; the test suites of crates/dfi
# (negatives, boundaries, catalogue) and the DDR5 E2E (crates/dfi-phy) must fail for each mutant. Output: label, delta, status (killed / survived / na),
# the first failing test.
#
#   tools/dfi/mutate.sh <out.tsv> [worker core list, default "1 2"]
#   CARGO_TARGET_DIR must point outside the repository.
#   BIN_FILTER=<regex>  only the test binaries whose file name matches (e.g. "_e2e": which mutants the PHY E2E runs decide on their own: without the filter the
#                       first failing binary is reported and the boundary tests, which run first, take the credit)
#   TARGETS_ONLY="a b"  only these limits (a name that is no limit is a control: it must come out `na`)
set -u
OUT=${1:?out file}
CORES=${2:-"1 2"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
cd "$(dirname "$0")/../.."
# MODE=generic (default): the DFI 6.0.1 checker (+ the DDR5 E2E); MODE=ddr4: the DFI 4.0 checker of crates/ddr4-dfi (catalogue tests)
if [ "${MODE:-generic}" = ddr4 ]; then
  PKGS="cargo test -j4 --release -p ddr4-dfi --features mutation --test catalogue --test boundaries"; SRC=crates/ddr4-dfi/src/mutation.rs
else
  PKGS="cargo test -j4 --release -p dfi -p dfi-phy --features dfi/mutation"; SRC=crates/dfi/src/mutation.rs
fi

declare -a BINS
while read -r path; do BINS+=("$path"); done < <($PKGS --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
if [ -n "${BIN_FILTER:-}" ]; then
  KEEP=()
  for b in "${BINS[@]}"; do if [[ "$(basename "$b")" =~ $BIN_FILTER ]]; then KEEP+=("$b"); fi; done
  BINS=("${KEEP[@]}")
fi
[ "${#BINS[@]}" -ge 1 ] || { echo "no test binaries"; exit 1; }

TARGETS=$(sed -n '/pub const TARGETS/,/^];/p' "$SRC" | sed -n 's/^ *"\(.*\)",$/\1/p')
[ -n "${TARGETS_ONLY:-}" ] && TARGETS=$TARGETS_ONLY
MARK=$OUT.mark

one() {
  local core=$1 name=$2 delta=$3 res="" b out rc
  rm -f "$MARK.$core"
  for b in "${BINS[@]}"; do
    out=$(DFI_MUTATE="$name:$delta" DFI_MUTATE_MARK="$MARK.$core" timeout 600 taskset -c "$core" "$b" --test-threads=1 2>&1)
    rc=$?
    if [ $rc != 0 ]; then
      res=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | head -1 | sed 's/test \(.*\) \.\.\. FAILED/\1/')
      [ -z "$res" ] && res="$(basename "$b") exit $rc (checker construction rejected the mutant or a panic)"
      echo -e "$name\t$delta\tkilled\t$res"
      return
    fi
  done
  if [ -e "$MARK.$core" ]; then echo -e "$name\t$delta\tsurvived\t"; else echo -e "$name\t$delta\tna\t"; fi
}

worker() {
  local core=$1 idx=$2 n=$3 i=0 name delta
  for name in $TARGETS; do
    for delta in +1 -1; do
      if [ $((i % n)) = "$idx" ]; then one "$core" "$name" "$delta" >>"$OUT.$idx"; fi
      i=$((i + 1))
    done
  done
}

set -- $CORES
N=$#
: >"$OUT"
idx=0
for c in $CORES; do : >"$OUT.$idx"; worker "$c" "$idx" "$N" & idx=$((idx + 1)); done
wait
cat "$OUT".[0-9]* >"$OUT"
rm -f "$OUT".[0-9]* "$MARK".*
