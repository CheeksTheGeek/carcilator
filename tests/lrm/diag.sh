#!/bin/bash
# usage: diag.sh <lint|interp|native> <dir>  -- per <name>.sv with <name>.expect (error | ok | ok:<substring>) print "<VERDICT> <name>".
# error expected: PASS = a real %Error (not only warnings promoted to fatal), PARTIAL = only warnings made it fatal, FAIL = accepted silently.
# ok expected: run with -Wno-fatal --four-state; PASS = exit 0 (and substring printed, when given).
. "$(dirname "$0")/env.sh"
mode=$1; dir=$2
run() { # $1 = extra flags
  d=$WORK/diag-$mode-$n; rm -rf $d; mkdir -p $d
  case $mode in
    lint) out=$(cd $d && timeout 60 $CARCILATOR_BIN --lint-only $1 --top-module t $f 2>&1); rc=$? ;;
    interp) out=$(cd $d && timeout 120 $CARCILATOR_BIN --interp $1 --binary --top-module t $f -Mdir obj 2>&1 && timeout 60 ./obj/Vt 2>&1); rc=$? ;;
    native) out=$(cd $d && CARCILATOR_CODEGEN=native-only CARCILATOR_TARGET_DIR=$WORK/rtpool timeout 900 $CARCILATOR_BIN $1 --binary --top-module t $f -Mdir obj 2>&1 && timeout 60 ./obj/Vt 2>&1); rc=$? ;;
  esac
}
for f in $dir/*.sv; do
  f=$(readlink -f $f); n=$(basename ${f%.sv}); exp=$(cat ${f%.sv}.expect)
  case $exp in
    error) if [ $mode = native ]; then echo "SKIP $n"; continue; fi; run "--four-state"
      if [ $rc -eq 0 ]; then v=FAIL
      elif echo "$out" | grep -E '^%Error' | grep -qv 'Exiting due to'; then v=PASS
      else v=PARTIAL; fi ;;
    ok) run "--four-state -Wno-fatal"; [ $rc -eq 0 ] && v=PASS || v=FAIL ;;
    ok:*) run "--four-state -Wno-fatal"; if [ $rc -eq 0 ] && echo "$out" | grep -qF -- "${exp#ok:}"; then v=PASS; else v=FAIL; fi ;;
  esac
  echo "$v $n"
done
