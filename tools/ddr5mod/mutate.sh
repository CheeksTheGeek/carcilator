#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation run of the ddr5mod checkers: every limit key of docs/ref/ddr5mod/mutation-keys.txt (the `lim("<key>", base)` literals of
# crates/ddr5mod/src) is offset by +1 and by -1 (DDR5MOD_MUTATE=<key>:<delta>, cargo feature `mutation`); a mutant is KILLED when at least
# one test executable fails, and it only counts when its key was actually read (DDR5MOD_MUTATE_MARK file written). Survivors and unreached
# keys are listed; docs/ref/ddr5mod/mutation-report.md explains each (equivalent mutants), nothing may be left unexplained.
# Usage: tools/ddr5mod/mutate.sh [key-substring ...]
# Env: JOBS (parallel mutants, default 6), MUT_TIMEOUT (per mutant, default 900 s), MEM_BYTES (default 8 GiB), OUT_ROOT, CORES.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/d5mod/mut}
JOBS=${JOBS:-6}
MUT_TIMEOUT=${MUT_TIMEOUT:-900}
MEM_BYTES=${MEM_BYTES:-8589934592}
CORES=(${CORES:-2 3 4 5 6 7 8 9 10 11 12 13})
export PATH=/root/.cargo/bin:$PATH CARGO_PROFILE_RELEASE_DEBUG=0 TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/d5mod}
export CARGO_TARGET_DIR=${MUT_TARGET_DIR:-/mnt/bulk/carc-target/d5mod-mut}
mkdir -p "$OUT_ROOT" "$TMPDIR"
: > "$OUT_ROOT/results.txt"
WANT=("$@")
cd "$HERE/crates/ddr5mod" || exit 1
# build the mutation-featured test executables once (the integration tests and the unit tests)
taskset -c 1-15,17-31 cargo test -j4 --release --features mutation --no-run --message-format=json 2>/dev/null \
  | python3 -I -c 'import sys,json
for l in sys.stdin:
    try: m=json.loads(l)
    except Exception: continue
    if m.get("reason")=="compiler-artifact" and m.get("executable") and m.get("profile",{}).get("test"):
        print(m["executable"])' > "$OUT_ROOT/exes.txt"
[ -s "$OUT_ROOT/exes.txt" ] || { echo "no test executables built"; exit 1; }
KEYS=$(grep -v '^$' "$HERE/docs/ref/ddr5mod/mutation-keys.txt")
pids=(); n=0
run_one() { # key delta core
  local key=$1 d=$2 core=$3 mark="$OUT_ROOT/mark_${1}_${2}" killed=0 e
  rm -f "$mark"
  while read -r e; do
    ( cd "$HERE/crates/ddr5mod" && DDR5MOD_MUTATE="$key:$d" DDR5MOD_MUTATE_MARK="$mark" taskset -c "$core" prlimit --as="$MEM_BYTES" -- timeout "$MUT_TIMEOUT" "$e" -q >/dev/null 2>&1 ) || { killed=1; break; }
  done < "$OUT_ROOT/exes.txt"
  if [ ! -f "$mark" ]; then echo "$key|$d|UNREACHED"; elif [ $killed = 1 ]; then echo "$key|$d|KILLED"; else echo "$key|$d|SURVIVED"; fi
}
for key in $KEYS; do
  if [ ${#WANT[@]} -gt 0 ]; then
    hit=0; for w in "${WANT[@]}"; do case "$key" in *"$w"*) hit=1 ;; esac; done
    [ $hit = 1 ] || continue
  fi
  for d in 1 -1; do
    core=${CORES[$((n % ${#CORES[@]}))]}; n=$((n + 1))
    ( run_one "$key" "$d" "$core" >> "$OUT_ROOT/results.txt" ) &
    pids+=($!)
    if [ ${#pids[@]} -ge "$JOBS" ]; then wait "${pids[0]}"; pids=("${pids[@]:1}"); fi
  done
done
wait
total=$(wc -l < "$OUT_ROOT/results.txt")
killed=$(grep -c '|KILLED$' "$OUT_ROOT/results.txt")
echo "mutants: $total  killed: $killed"
sort "$OUT_ROOT/results.txt" > "$OUT_ROOT/results.sorted"
grep -v '|KILLED$' "$OUT_ROOT/results.sorted" || true
[ "$total" -gt 0 ] && [ "$killed" = "$total" ]
