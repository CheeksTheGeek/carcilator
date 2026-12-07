#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the CXL rule checkers (crates/cxl/src/mutation.rs, feature `mutation`). The mutants:
#   <ID>:off            the rule never reports            <ID>:on             the rule reports on every evaluation
#   <ID>:th:<i>:+1|-1   threshold i of the rule moved      <ID>:skip:<i>       sub-condition i of the rule deleted
# `off` and `on` exist for every rule of the catalogue; th / skip targets are the hook call sites the test suites reach (list mode: every `th` / `skip` call appends
# `<id> th|skip <i>` to CXL_MUTATE_LIST). For each mutant the fast test binaries run with CXL_MUTATE set: killed = some test fails, survived = all pass,
# timeout = a suite hit its 300 s limit (never counted as a kill), n/a = the marker file shows the mutated spot was never reached.
#
#   tools/cxl/mutate.sh <out.tsv> [worker core list, default "2 3 4 5"]   (list runs are sequential and write whole lines with one write(2); torn lines are refused)
#   CARGO_TARGET_DIR must point outside the repository. Output: label, status, killed-by (also <out.tsv>.targets). Env: MUT_FILTER (see below).
set -u
OUT=${1:?out file}
CORES=${2:-"2 3 4 5"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
export PATH=/root/.cargo/bin:$PATH
cd "$(dirname "$0")/../.."
HERE=$(pwd)
SUITES="catalogue negatives limits maxmsg cleanflows link68 link256 armux port io tl hdm switch swwin swacs swnew swmfd"
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(taskset -c 1-15,17-31 cargo test -j2 -p cxl --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
for s in $SUITES; do [ -n "${BIN[$s]:-}" ] || { echo "no test binary $s"; exit 1; }; done

# ---- targets
LIST=$OUT.list
: > "$LIST"
for s in $SUITES; do (cd "$HERE/crates/cxl" && CXL_MUTATE_LIST="$LIST" taskset -c 2 "${BIN[$s]}" --test-threads=4 >/dev/null 2>&1) || { echo "list run of $s failed"; exit 1; }; done
# every list line must be exactly `CXL-<LETTERS><DIGITS> th|skip <n>`: a torn line (two list writers interleaving) would become a bogus mutant label, so refuse it
bad=$(grep -vcE '^CXL-[A-Z]+[0-9]+ (th|skip) [0-9]+$' "$LIST")
[ "$bad" = 0 ] || { echo "malformed lines in $LIST:"; grep -vE '^CXL-[A-Z]+[0-9]+ (th|skip) [0-9]+$' "$LIST"; exit 1; }
TARGETS=$OUT.targets
{
  grep -o '"CXL-[A-Z]*[0-9]*"' "$HERE/crates/cxl/src/rules.rs" | tr -d '"' | sort -u | awk '{print $1":off"; print $1":on"}'
  sort -u "$LIST" | awk '$2=="th"{print $1":th:"$3":+1"; print $1":th:"$3":-1"} $2=="skip"{print $1":skip:"$3}'
} > "$TARGETS"
# MUT_FILTER (an extended regular expression on the mutant label, e.g. 'CXL-(SW[4-9]|SW1[0-2]|AC)'): run only the mutants of the rules a change touched
# every label is well formed too, and every worker line is one whole record (checked again on the result below)
bad=$(grep -vcE '^CXL-[A-Z]+[0-9]+:(off|on|skip:[0-9]+|th:[0-9]+:[+-]1)$' "$TARGETS")
[ "$bad" = 0 ] || { echo "malformed mutant labels in $TARGETS"; exit 1; }
if [ -n "${MUT_FILTER:-}" ]; then grep -E "$MUT_FILTER" "$TARGETS" > "$TARGETS.f" && mv "$TARGETS.f" "$TARGETS"; fi

MARK=$OUT.mark
# run <core> <spec>: prints the failing tests (suite::test) and sets APPLIED=1 when the marker fired
run() {
  local core=$1 spec=$2 s out rc
  RES=""
  TIMED=0
  rm -f "$MARK.$core"
  for s in $SUITES; do
    out=$(cd "$HERE/crates/cxl" && CXL_MUTATE="$spec" CXL_MUTATE_MARK="$MARK.$core" timeout 300 prlimit --as=8589934592 -- taskset -c "$core" "${BIN[$s]}" --test-threads=1 2>&1)
    rc=$?
    if [ $rc = 124 ]; then
      # a timeout is NOT a kill (a mutant that only makes a test slow is not caught by any assertion): reported as `timeout`, counted among the unexplained
      RES+="$s::TIMEOUT"$'\n'; TIMED=1
      break
    elif [ $rc != 0 ]; then
      f=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | sed "s/^/$s::/")
      [ -n "$f" ] && RES+="$f"$'\n' || RES+="$s::exit$rc"$'\n'
      break   # the first failing suite is enough: killed
    fi
  done
  APPLIED=0
  [ -e "$MARK.$core" ] && APPLIED=1
}

worker() {
  local core=$1 idx=$2 n=$3 i=0 spec
  while read -r spec; do
    if [ $((i % n)) = "$idx" ]; then
      run "$core" "$spec"
      k=$(grep -v '^$' <<<"$RES" | tr '\n' ' ')
      if [ $TIMED = 1 ]; then echo -e "$spec\ttimeout\t$k"
      elif [ -n "$k" ]; then echo -e "$spec\tkilled\t$k"
      elif [ $APPLIED = 1 ]; then echo -e "$spec\tsurvived\t"
      else echo -e "$spec\tna\t"; fi >> "$OUT.$idx"
    fi
    i=$((i + 1))
  done < "$TARGETS"
}

set -- $CORES
N=$#
idx=0
for c in $CORES; do : > "$OUT.$idx"; worker "$c" "$idx" "$N" & idx=$((idx + 1)); done
wait
cat "$OUT".[0-9]* | sort > "$OUT"
# the result has exactly one line per target, each a whole record
nres=$(wc -l < "$OUT"); ntg=$(wc -l < "$TARGETS")
badres=$(grep -vcE $'^CXL-[A-Z]+[0-9]+:(off|on|skip:[0-9]+|th:[0-9]+:[+-]1)\t(killed|survived|na|timeout)\t' "$OUT")
[ "$nres" = "$ntg" ] && [ "$badres" = 0 ] || { echo "result has $nres lines for $ntg targets, $badres malformed"; exit 1; }
rm -f "$OUT".[0-9]* "$MARK".*
echo "targets: $(wc -l < "$TARGETS")  killed: $(grep -c $'\tkilled\t' "$OUT")  survived: $(grep -c $'\tsurvived\t' "$OUT")  timeout: $(grep -c $'\ttimeout\t' "$OUT")  n/a: $(grep -c $'\tna\t' "$OUT")"
