#!/bin/bash
# rec_all.sh cpu secs cfg... : perf record def (or DEFDIR) / ts / ver on the counter test, classify -> perf/<D>_<c>.<v>.json
. /mnt/ssd/carc-lanes/v9-bench/env.sh
cpu=$1; secs=$2; shift 2
for cfg in "$@"; do
 d=${cfg%%:*}; c=${cfg##*:}
 t=$(python3 - <<PY
import json,os
ex="/mnt/bulk/carc-bench/rtlmeter/work/$d/$c/execute-0"
ts=[]
for t in os.listdir(ex):
    try: ts.append((json.load(open(f"{ex}/{t}/_execute/time.json"))["elapsed"],t))
    except Exception: pass
ts.sort(); big=[x for x in ts if x[0]>5]
print((big[0] if big else ts[-1])[1])
PY
)
 for v in ${VARS:-def ts ver}; do
  vv=$v; [ $v = def ] && [ -n "$DEFDIR" ] && vv=$DEFDIR
  out=$L/perf/${d}_$c.$t.$vv
  [ -f $out.json ] && continue
  $L/rec.sh $cpu $cfg $t $v $secs
  mv $L/perf/${d}_$c.$t.$v.data $out.data
  python3 $L/cls2.py $out.data 15 > $out.json 2>/dev/null
  rm -f $out.data
 done
done
