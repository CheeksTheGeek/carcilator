#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run over the SCE-MI checkers (crates/scemi/src/mutation.rs). Two kinds of mutants, every one of which the test suites of
# crates/scemi (rule negatives, catalogue gate, pipe / function / macro semantics) must kill:
#   skip:<file>:<line>   the violation reported by the check at that line is deleted (every `Violations::push`, `note`, `World::report`,
#                        `Infra::viol` and `fail` call of the checkers is a site; the site list is read from the source)
#   off:<name>:+1 / -1   a numeric limit of a check (a call of `mutation::off`) moved by one
# `na` = no test reached the mutant (the hook was never applied); `survived` = reached, no test failed.
#
#   tools/scemi/mutate.sh <out.tsv> [worker cores, default "1 2 3 4"]
#   CARGO_TARGET_DIR must point outside the repository. CONTROL: a mutant that names nothing must come out `na`.
set -u
OUT=${1:?out file}
CORES=${2:-"1 2 3 4"}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
export PATH=/root/.cargo/bin:$PATH
cd "$(dirname "$0")/../.."
taskset -c 1-15,17-31 cargo build -j4 --release -p scemi --bin scemi-sites >/dev/null 2>&1 || { echo "build of scemi-sites failed"; exit 1; }

declare -a BINS
while read -r path; do BINS+=("$path"); done < <(taskset -c 1-15,17-31 cargo test -j4 --release -p scemi --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
# the gate test reads this very report: it is not part of what kills a mutant
KEEP=()
for b in "${BINS[@]}"; do case "$(basename "$b")" in gate-*) ;; *) KEEP+=("$b") ;; esac; done
BINS=("${KEEP[@]}")
[ "${#BINS[@]}" -ge 1 ] || { echo "no test binaries"; exit 1; }
# baseline: every test binary passes without a mutant (otherwise every mutant would count as killed)
for b in "${BINS[@]}"; do
  taskset -c 1 timeout 120 "$b" --test-threads=1 >/dev/null 2>&1 || { echo "baseline fails: $b"; exit 1; }
done

# --- the mutants
TARGETS=$(mktemp)
SRC=crates/scemi/src
# the sites: the checkers' reporting calls, multi-line calls included (one implementation, crates/scemi/src/mutation.rs, shared with the gate)
"$CARGO_TARGET_DIR/release/scemi-sites" "$SRC" > "$TARGETS"
# limits: every named hook, moved both ways
grep -rhoE 'mutation::off\("[a-z_0-9]+"' "$SRC" --include=*.rs | sed -E 's/.*\("(.*)"/\1/' | sort -u | while read -r n; do echo "off:$n:+1"; echo "off:$n:-1"; done >> "$TARGETS"
echo "off:control_nothing:+1" >> "$TARGETS"
echo "skip:crates/scemi/src/nothing.rs:1" >> "$TARGETS"
N=$(wc -l < "$TARGETS")
echo "mutants: $N, test binaries: ${#BINS[@]}" >&2

MARK=$OUT.mark
one() {
  local core=$1 mut=$2 b out rc res=""
  rm -f "$MARK.$core"
  for b in "${BINS[@]}"; do
    out=$(SCEMI_MUTATE="$mut" SCEMI_MUTATE_MARK="$MARK.$core" timeout 60 taskset -c "$core" "$b" --test-threads=1 2>&1)
    rc=$?
    if [ $rc = 124 ]; then
      echo -e "$mut\ttimeout\t$(basename "$b")"
      return
    fi
    if [ $rc != 0 ]; then
      res=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | head -1 | sed 's/test \(.*\) \.\.\. FAILED/\1/')
      [ -z "$res" ] && res="$(basename "$b") exit $rc"
      echo -e "$mut\tkilled\t$res"
      return
    fi
  done
  if [ -e "$MARK.$core" ]; then echo -e "$mut\tsurvived\t"; else echo -e "$mut\tna\t"; fi
}

worker() {
  local core=$1 idx=$2 n=$3 i=0 mut
  while read -r mut; do
    if [ $((i % n)) = "$idx" ]; then one "$core" "$mut" >>"$OUT.$idx"; fi
    i=$((i + 1))
  done < "$TARGETS"
}

set -- $CORES
NW=$#
rm -f "$OUT".[0-9]*
i=0
for c in "$@"; do
  worker "$c" "$i" "$NW" &
  i=$((i + 1))
done
wait
# the report: controls must be `na`; a mutant that survived or was not reached is `equivalent` only when tools/scemi/mutants_equivalent.tsv
# explains it (mutant<TAB>why); everything else stays `survived` / `na` and fails the gate (crates/scemi/tests/gate.rs)
EQ=tools/scemi/mutants_equivalent.tsv
{
  echo "# Mutation report of the SCE-MI checkers: tools/scemi/mutate.sh (columns: mutant, status, killed by / explanation)"
  cat "$OUT".[0-9]* | sort | awk -F'\t' -v eq="$EQ" '
    BEGIN { while ((getline line < eq) > 0) { split(line, a, "\t"); why[a[1]] = a[2] } }
    {
      m = $1; st = $2; note = $3
      if ((m ~ /control_nothing/ || m ~ /nothing\.rs/) && st == "na") { st = "control"; note = "names nothing: the hook is never applied (must be na)" }
      else if ((st == "survived" || st == "na") && (m in why)) { note = (st == "na" ? "not reached: " : "reached, not told apart: ") why[m]; st = "equivalent" }
      print m "\t" st "\t" note
    }'
} > "$OUT"
rm -f "$OUT".[0-9]* "$MARK".*
awk -F'\t' '!/^#/ {c[$2]++} END {for (k in c) printf "%s %d\n", k, c[k]}' "$OUT" | sort >&2
rm -f "$TARGETS"
