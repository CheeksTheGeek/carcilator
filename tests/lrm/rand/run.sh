#!/bin/bash
# Usage: run.sh [name...]  (env: CARCILATOR_BIN, TMPDIR) -- runs each tests/lrm/rand/*.sv on the
# interpreter and on native generated code and diffs the PASS/FAIL lines against the .golden.
here=$(cd "$(dirname "$0")" && pwd)
bin=${CARCILATOR_BIN:?set CARCILATOR_BIN}
work=$(mktemp -d "${TMPDIR:-/tmp}/lrmrand.XXXXXX")
rc=0
names=("$@"); [ ${#names[@]} = 0 ] && names=($(cd "$here" && ls *.sv | sed 's/\.sv$//'))
for n in "${names[@]}"; do
  for mode in interp native; do
    ( cd "$work" && rm -rf obj_dir
      if [ $mode = interp ]; then
        timeout 300 "$bin" --interp-run --interp-cwd . -- --interp -cc --binary --timing --top-module t "$here/$n.sv" 2>&1
      else
        CARCILATOR_CODEGEN=native-only timeout 600 "$bin" --binary --timing --top-module t "$here/$n.sv" >/dev/null 2>&1
        timeout 120 ./obj_dir/Vt 2>&1
      fi ) | grep -E '^(PASS|FAIL)' > "$work/$n.$mode.out"
    if diff -q "$work/$n.$mode.out" "$here/$n.golden" >/dev/null; then echo "ok   $n $mode"; else echo "FAIL $n $mode"; diff "$work/$n.$mode.out" "$here/$n.golden" | head -5; rc=1; fi
  done
done
rm -rf "$work"
exit $rc
