#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the HBM2 timing checker (crates/hbm2/src/mutation.rs). For every rule of docs/ref/hbm2/rules.toml and each direction
# (+1 / -1 clock for rules checked in clocks, +1 / -1 ps for rules checked in picoseconds; both the minimum and the maximum side of a limit move) it runs
# the CHK suite (stage 1) and, when that passes, the whole test suite (stage 2), with HBM2_MUTATE set, and records killed / survived / na (the
# mutated limit was never evaluated by any test: the marker file HBM2_MUTATE_MARK was not created, so an unhooked rule cannot pass silently).
#
#   tools/hbm2/mutate.sh <out.tsv> [workers, default 4] [rule id list file, default: every rule of rules.toml]
#   CARGO_TARGET_DIR must point outside the repository. Output: rule, spec, status, killed-by.
set -u
OUT=${1:?out file}
WORKERS=${2:-4}
LIST=${3:-}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
CPUS=${CPUS:-"1 2 3 4"}
cd "$(dirname "$0")/../.."
declare -A BIN
while read -r path; do
  n=$(basename "$path"); n=${n%%-*}; BIN[$n]=$path
done < <(taskset -c 1-15,17-31 cargo test -j4 -p hbm2 --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
[ -n "${BIN[chk]:-}" ] || { echo "no chk test binary"; exit 1; }
if [ -n "$LIST" ]; then RULES=$(grep -v '^$' "$LIST"); else RULES=$(python3 -I - <<'E'
import tomllib
for r in tomllib.load(open('docs/ref/hbm2/rules.toml', 'rb'))['rule']:
    print(r['id'])
E
); fi

run() {
  local core=$1 spec=$2 b=$3 out rc
  rm -f "$MARK.$core"
  out=$(HBM2_MUTATE="$spec" HBM2_MUTATE_MARK="$MARK.$core" timeout 900 taskset -c "$core" "${BIN[$b]}" --test-threads=1 2>&1)
  rc=$?
  [ $rc != 0 ] && ! grep -q '\.\.\. FAILED' <<<"$out" && RES+="$b::exit$rc"$'\n'
  [ -e "$MARK.$core" ] && APPLIED=1
  RES+=$(grep -o 'test [^ ]* \.\.\. FAILED' <<<"$out" | sed 's/test \(.*\) \.\.\. FAILED/\1/' | sed "s/^/$b::/")$'\n'
}

one() {
  local core=$1 rule=$2 delta=$3 full k b
  full="$rule:$delta"
  APPLIED=0; RES=""
  run "$core" "$full" chk
  k=$(grep -v '^$' <<<"$RES")
  if [ -n "$k" ]; then echo -e "$rule\t$full\tkilled\t$(tr '\n' ' ' <<<"$k" | cut -c1-200)"; return; fi
  RES=""
  for b in "${!BIN[@]}"; do
    case $b in chk|hbm2) continue ;; esac
    run "$core" "$full" "$b"
  done
  k=$(grep -v '^$' <<<"$RES")
  if [ -n "$k" ]; then echo -e "$rule\t$full\tkilled-stage2\t$(tr '\n' ' ' <<<"$k" | cut -c1-200)"; return; fi
  if [ $APPLIED = 1 ]; then echo -e "$rule\t$full\tsurvived\t"; else echo -e "$rule\t$full\tna\t"; fi
}

worker() {
  local core=$1 idx=$2 n=$3 i=0 rule delta
  for rule in $RULES; do
    for delta in ${DELTAS:-+1 -1}; do
      if [ $((i % n)) = "$idx" ]; then one "$core" "$rule" "$delta" >>"$OUT.$idx"; fi
      i=$((i + 1))
    done
  done
}

MARK=$OUT.mark
set -- $CPUS
: >"$OUT"
idx=0
for c in $CPUS; do
  [ "$idx" -ge "$WORKERS" ] && break
  : >"$OUT.$idx"; worker "$c" "$idx" "$WORKERS" & idx=$((idx + 1))
done
wait
cat "$OUT".[0-9]* >"$OUT"
rm -f "$OUT".[0-9]* "$MARK".*
echo "killed $(grep -c -P '\tkilled' "$OUT") (stage 2: $(grep -c killed-stage2 "$OUT")), survived $(grep -c survived "$OUT"), na $(grep -c -P '\tna\t' "$OUT"), total $(wc -l <"$OUT")"
