#!/bin/bash
# Run LRM probes in both engines.  Usage: run.sh <carcilator-bin> <work-dir> <file.sv>...
# A probe file may hold several independent designs separated by lines "//// PROBE <name>"
# (text before the first marker is a header prepended to each); each is built and run on its own, so one
# unsupported construct only loses its own rules.  Top module is always `t`.
# Self-checking probes print "PASS <rule>" / "FAIL <rule>" via chk("<rule>", cond).
# A file whose first line is "// EXPECT-ERROR: ..." must be rejected by --lint-only.
# Output: "RULE <probe> <engine> <PASS|FAIL|MISSING> <id>" per rule, and one summary line per probe and engine:
#   <probe> <engine> PASS=n FAIL=n MISSING=n rc=r | BUILDFAIL(rc) | ERR-OK | ERR-MISSED
BIN=$1; W=$2; shift 2
mkdir -p "$W"
for f0 in "$@"; do
  f=$(readlink -f "$f0"); base=$(basename "$f" .sv)
  if head -1 "$f" | grep -q '^// EXPECT-ERROR'; then
    for e in interp native; do
      if timeout 120 "$BIN" --lint-only "$f" >"$W/$base.$e.log" 2>&1; then echo "$base $e ERR-MISSED"; else echo "$base $e ERR-OK"; fi
    done
    continue
  fi
  rm -f "$W/$base"__*.sv
  awk -v w="$W" -v b="$base" '
    /^\/\/\/\/ PROBE /{ name=$3; out=w "/" b "__" name ".sv"; printf "%s", hdr > out; next }
    { if (name=="") hdr = hdr $0 "\n"; else print >> out }' "$f"
  if ls "$W/$base"__*.sv >/dev/null 2>&1; then probes=$(ls "$W/$base"__*.sv); else probes=$f; fi
  for p in $probes; do
    pb=$(basename "$p" .sv)
    exp=$(grep -o 'chk("[^"]*"' "$p" | sed 's/chk("//;s/"//' | sort -u)
    for e in interp native; do
      d="$W/$pb.$e"; rm -rf "$d"; mkdir -p "$d"
      if [ $e = interp ]; then
        ( cd "$d" && timeout 300 "$BIN" --interp --timing --binary -Wno-fatal $LRM_FLAGS --top-module t --Mdir m --prefix Vt -o Vt "$p" ) >"$d/build.log" 2>&1 \
          && ( cd "$d" && timeout 60 ./m/Vt ) >"$d/run.log" 2>&1
      else
        ( cd "$d" && CARCILATOR_CODEGEN=native-only timeout 600 "$BIN" --timing --binary -Wno-fatal $LRM_FLAGS --top-module t --Mdir m --prefix Vt -o Vt "$p" ) >"$d/build.log" 2>&1 \
          && ( cd "$d" && timeout 60 ./m/Vt ) >"$d/run.log" 2>&1
      fi
      rc=$?
      if [ ! -s "$d/run.log" ] && [ $rc -ne 0 ]; then echo "$pb $e BUILDFAIL(rc=$rc) $(grep -m1 -o 'Unsupported in carcilator.*\|%Error[^:]*: .*' "$d/build.log" | cut -c1-110)"; continue; fi
      np=0; nf=0; nm=0
      # "// LOG <id> <egrep>" lines: the combined run output must match the regex (run-time diagnostics)
      while read -r _ _ lid lre; do
        if grep -Eq "$lre" "$d/run.log"; then echo "RULE $pb $e PASS $lid"; np=$((np+1)); else echo "RULE $pb $e FAIL $lid"; nf=$((nf+1)); fi
      done < <(grep -E '^// LOG ' "$p")
      for r in $exp; do
        if grep -q "^PASS $r\$" "$d/run.log"; then echo "RULE $pb $e PASS $r"; np=$((np+1))
        elif grep -q "^FAIL $r\$" "$d/run.log"; then echo "RULE $pb $e FAIL $r"; nf=$((nf+1))
        else echo "RULE $pb $e MISSING $r"; nm=$((nm+1)); fi
      done
      echo "$pb $e PASS=$np FAIL=$nf MISSING=$nm rc=$rc"
    done
  done
done
