#!/bin/bash
# Usage: run.sh [name...]  (env: CARCILATOR_BIN, TMPDIR) -- runs each tests/lrm/rand/*.sv on the
# interpreter and on native generated code and diffs the PASS/FAIL lines against the .golden.
# A probe with a sibling `<name>.alt.sv` is stability-checked too: the alternative source (same
# program with lines inserted and things appended) must print every `D ...` line the probe prints.
here=$(cd "$(dirname "$0")" && pwd)
bin=${CARCILATOR_BIN:?set CARCILATOR_BIN}
work=$(mktemp -d "${TMPDIR:-/tmp}/lrmrand.XXXXXX")
rc=0
names=("$@"); [ ${#names[@]} = 0 ] && names=($(cd "$here" && ls *.sv | grep -v '\.alt\.sv$' | sed 's/\.sv$//'))
runsv() { # src mode -> raw output
  ( cd "$work" && rm -rf obj_dir
    if [ "$2" = interp ]; then
      timeout 300 "$bin" --interp-run --interp-cwd . -- --interp -cc --binary --timing --top-module t "$1" 2>&1
    else
      CARCILATOR_CODEGEN=native-only timeout 600 "$bin" --binary --timing --top-module t "$1" >/dev/null 2>&1
      timeout 120 ./obj_dir/Vt 2>&1
    fi )
}
for n in "${names[@]}"; do
  for mode in interp native; do
    runsv "$here/$n.sv" $mode > "$work/$n.$mode.raw"
    grep -E '^(PASS|FAIL)' "$work/$n.$mode.raw" > "$work/$n.$mode.out"
    if diff -q "$work/$n.$mode.out" "$here/$n.golden" >/dev/null; then echo "ok   $n $mode"; else echo "FAIL $n $mode"; diff "$work/$n.$mode.out" "$here/$n.golden" | head -5; rc=1; fi
    if [ -f "$here/$n.alt.sv" ]; then
      runsv "$here/$n.alt.sv" $mode > "$work/$n.$mode.alt"
      grep -E '^D ' "$work/$n.$mode.raw" | sort > "$work/$n.$mode.d0"
      grep -E '^D ' "$work/$n.$mode.alt" | sort > "$work/$n.$mode.d1"
      miss=$(comm -23 "$work/$n.$mode.d0" "$work/$n.$mode.d1")
      if [ -z "$miss" ] && [ -s "$work/$n.$mode.d0" ]; then echo "ok   $n $mode (stable under edits)"; else echo "FAIL $n $mode (draws moved by edits)"; echo "$miss" | head -5; rc=1; fi
    fi
  done
done
rm -rf "$work"
exit $rc
