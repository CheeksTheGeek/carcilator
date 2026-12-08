#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of crates/hmc (every file of crates/hmc/src; the models and the checker, phy.rs included). Three drivers:
#   hooks  every numeric limit hooked with `lim("<name>", ..)` / `limu(..)` shifted by +1 and -1, and every rule of docs/ref/hmc/rules.md switched off (`off:<id>`), as in
#          tools/sata/mutate.sh: a mutant is killed when any test binary fails with HMC_MUTATE set, `survived` when all pass although the mutated code ran (HMC_MUTATE_MARK),
#          `na` when no test reached it.
#   emit   tools/mutate/mutate.py on the rule emission sites of crates/hmc/src/chk.rs (`self.v(Rule::X, ..)`: disable, invert guard, literal +-1, comparison twin, &&/||).
#   region tools/mutate/mutate.py --region --invert-regions over the whole of every other source file (literals, comparisons, &&/||, guards): the model code, link layer, codecs,
#          tables and phy.rs, which no emission site reaches. Results are `tools/hmc/mutation-*.tsv`.
# A survivor must be listed in tools/hmc/mutation-explained.tsv (label <TAB> reason, an equivalent mutant) or a new test kills it; the run fails on any unexplained one.
# Usage: tools/hmc/mutate.sh [hooks|emit|region|all]        (default all)
# Env: MUT_EXTRA (extra mutate.py args, e.g. --stage1-only: survivors of stage 1 are reported SURVIVED1 without the slow full suite), WORKERS (default 8, at most 8), CPUS (core list for the hook driver, default 1-15,17-31), MUT_CAP_AS (default 8589934592), OUT_DIR (default tools/hmc),
#      CARGO_TARGET_DIR (prefix, default /mnt/bulk/carc-target/hmc5-mut), TMPDIR (scratch, default /mnt/bulk/carc-scratch-models/hmc5/tmp), ONLY (files of the region driver, default all)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
WHAT=${1:-all}
WORKERS=${WORKERS:-8}
[ "$WORKERS" -le 8 ] || WORKERS=8
CPUS=${CPUS:-1-15,17-31}
CAP=${MUT_CAP_AS:-8589934592}
OUT_DIR=${OUT_DIR:-$HERE/tools/hmc}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/hmc5-mut}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hmc5/tmp}
export PATH=/root/.cargo/bin:$PATH
mkdir -p "$TMPDIR" "$OUT_DIR"
cd "$HERE" || exit 1
EXPL="$OUT_DIR/mutation-explained.tsv"
[ -f "$EXPL" ] || printf '# mutant <TAB> reason (an equivalent mutant no test can tell apart). See docs/ref/hmc/mutation-report.md.\n' > "$EXPL"

unexplained=0
# explained <label>: 0 when the label has a written equivalence argument
explained() { grep -q "^$1	" "$EXPL"; }

hooks() {
  local out=$OUT_DIR/mutation-results.tsv bins=() n
  local list
  list=$(taskset -c "$CPUS" cargo test --release -p hmc --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
  # the cheap rule tests first; a killed mutant stops at the first failing binary
  for n in rules_pk rules_lk rules_lk2 rules_tx rules_misc rules_phy rules_ps class_runs catalogue clean; do
    while IFS= read -r b; do [ "$(basename "$b" | sed 's/-[0-9a-f]*$//')" = "$n" ] && bins+=("$b"); done <<< "$list"
  done
  [ "${#bins[@]}" -ge 6 ] || { echo "hooks: only ${#bins[@]} test binaries"; exit 1; }
  local lims rules
  mapfile -t lims < <(grep -rhoE 'limu?\("[A-Za-z_0-9]+"' crates/hmc/src | sed -E 's/limu?\("//; s/"//' | sort -u)
  mapfile -t rules < <(grep -oE '^\| HMC-[A-Z]+[0-9]+ ' docs/ref/hmc/rules.md | tr -d '| ')
  echo "hooks: limits ${#lims[@]}, rules ${#rules[@]}, test binaries ${#bins[@]}" >&2
  local mk
  mk=$(mktemp -d "$TMPDIR/hmcmark.XXXXXX")
  # one mutant: prints "<status>\t<killed by>"
  one() {
    local spec=$1 mark=$2 b killed=""
    rm -f "$mark"
    for b in "${bins[@]}"; do
      if ! HMC_MUTATE="$spec" HMC_MUTATE_MARK="$mark" taskset -c "$CPUS" prlimit --as="$CAP" -- timeout 900 "$b" --test-threads=2 > "$mark.out" 2>&1; then
        killed="$(basename "$b" | sed 's/-[0-9a-f]*$//'):$(grep -m1 -o 'test [^ ]* \.\.\. FAILED' "$mark.out" | sed 's/test \(.*\) \.\.\. FAILED/\1/')"
        break
      fi
    done
    if [ -n "$killed" ]; then printf 'killed\t%s\n' "$killed"
    elif [ -e "$mark" ]; then printf 'survived\t\n'
    else printf 'na\t\n'; fi
  }
  # baseline: every binary passes unmutated
  for b in "${bins[@]}"; do
    taskset -c "$CPUS" prlimit --as="$CAP" -- timeout 900 "$b" --test-threads=2 > "$mk/base.out" 2>&1 || { echo "hooks: baseline FAILS: $b"; exit 1; }
  done
  : > "$out.part"
  local specs=() s i=0
  for s in "${lims[@]}"; do specs+=("$s:+1" "$s:-1"); done
  for s in "${rules[@]}"; do specs+=("off:$s"); done
  for s in "${specs[@]}"; do
    i=$((i + 1))
    ( r=$(one "$s" "$mk/$i"); printf '%s\t%s\n' "$s" "$r" >> "$out.part" ) &
    if [ $((i % WORKERS)) -eq 0 ]; then wait; fi
  done
  wait
  sort "$out.part" > "$out"; rm -f "$out.part"; rm -rf "$mk"
  echo "hooks: mutants $(wc -l < "$out"), killed $(grep -c $'\tkilled\t' "$out"), survived $(grep -c $'\tsurvived\t' "$out"), not reached $(grep -c $'\tna\t' "$out")"
  local label status _
  while IFS=$'\t' read -r label status _; do
    [ "$status" = killed ] && continue
    explained "$label" || { echo "UNEXPLAINED $status: $label"; unexplained=$((unexplained + 1)); }
  done < "$out"
}

# source mutants through tools/mutate/mutate.py; results in <out>
srcmut() { # <out> <files...> -- <extra mutate.py args>
  local out=$1; shift
  local files=() extra=()
  while [ $# -gt 0 ] && [ "$1" != -- ]; do files+=("$1"); shift; done
  [ "${1:-}" = -- ] && shift
  extra=("$@" ${MUT_EXTRA:-})
  MUT_CORES=${MUT_CORES:-$CPUS} python3 -I tools/mutate/mutate.py --pkg hmc --files "${files[@]}" --out "$out" --workers "$WORKERS" --cap-as "$CAP" --no-baseline "${extra[@]}" > "$out.log" 2>&1
  local total killed surv cf to
  total=$(grep -c . "$out"); killed=$(awk -F'\t' '$8 ~ /^KILLED/' "$out" | wc -l); surv=$(awk -F'\t' '$8=="SURVIVED"' "$out" | wc -l)
  cf=$(awk -F'\t' '$8=="CFAIL"' "$out" | wc -l); to=$(awk -F'\t' '$8=="TIMEOUT"' "$out" | wc -l)
  echo "$(basename "$out"): mutants $total, killed $killed, survived $surv, compile-fail $cf, timeout $to"
  local id status
  while IFS=$'\t' read -r id _ _ _ _ _ _ status _; do
    case "$status" in KILLED*|CFAIL) continue ;; esac
    explained "$id" || { echo "UNEXPLAINED $status: $id"; unexplained=$((unexplained + 1)); }
  done < "$out"
}

emit() {
  srcmut "$OUT_DIR/mutation-source-emit.tsv" crates/hmc/src/chk.rs -- --stage1 "chk.rs=rules_ps,rules_pk,rules_lk,rules_lk2,rules_tx,rules_misc,rules_phy,catalogue"
}

region() {
  local f n regs=() files=()
  for f in ${ONLY:-addr atomic chk cmd crc cube host link mem phy pkt rules rules_since timing_gen}; do
    # production code only: the unit-test module (from `#[cfg(test)]` on) is not a mutation target
    n=$(grep -n -m1 '^#\[cfg(test)\]' "crates/hmc/src/$f.rs" | cut -d: -f1)
    n=$(( ${n:-$(( $(wc -l < "crates/hmc/src/$f.rs") + 1 ))} - 1 ))
    files+=("crates/hmc/src/$f.rs")
    regs+=(--region "crates/hmc/src/$f.rs:1-$n:$f")
  done
  srcmut "$OUT_DIR/mutation-source-region.tsv" "${files[@]}" -- "${regs[@]}" --invert-regions --stage1 "chk.rs=mut_region_c,rules_ps,rules_pk,rules_lk,rules_lk2,rules_tx,rules_misc,rules_phy;phy.rs=mut_region_c,rules_phy,clean;pkt.rs=mut_region_c;link.rs=link_flit,rules_lk,rules_lk2;host.rs=mut_region_a,class_runs;cmd.rs=mut_region_a;timing_gen.rs=mut_region_a;cube.rs=mut_region_d;addr.rs=mut_region_d;atomic.rs=mut_region_d;mem.rs=mut_region_d;crc.rs=mut_region_d"
}

case "$WHAT" in
  hooks) hooks ;;
  emit) emit ;;
  region) region ;;
  all) hooks; emit; region ;;
  *) echo "usage: $0 [hooks|emit|region|all]"; exit 2 ;;
esac
echo "unexplained: $unexplained"
[ "$unexplained" = 0 ]
