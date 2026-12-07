#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build every binary tools/ftile/run_all.sh needs, in parallel, into <scratch>/<tag>; then `SKIP_BUILD=1 tools/ftile/run_all.sh <scratch> ...` (the SAME scratch dir) runs them.
# Usage: tools/ftile/prebuild.sh <scratch dir> [modes...] ; Env: JOBS (default 8), SLOTS (core lists, one per job slot), FTILE_BUILD_TARGET
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
LIST=$S/prebuild.list
: > "$LIST"
PREBUILD_LIST=$LIST "$HERE/tools/ftile/run_all.sh" "$S" "$@" > /dev/null 2>&1
JOBS=${JOBS:-8}
read -r -a SL <<< "${SLOTS:-2-3 4-5 6-7 8-9 10-11 12-13 14-15 18-19 20-21 22-23 24-25 26-27}"
i=0
declare -A seen
while IFS='|' read -r tag cfg args; do
  [ -x "$S/$tag/obj/Vtb" ] && continue
  [ -n "${seen[$tag]:-}" ] && continue
  seen[$tag]=1
  while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do wait -n; done
  slot=${SL[$((i % ${#SL[@]}))]}; i=$((i + 1))
  ( mkdir -p "$S/$tag"; if TB_ARGS="$args" CPUS=$slot CARCILATOR_TARGET_DIR=${FTILE_BUILD_TARGET:-/mnt/bulk/carc-target/ftile/carc}-$tag timeout 3000 "$HERE/tools/ftile/build.sh" "$cfg" "$S/$tag" > "$S/$tag.build.log" 2>&1; then echo "built $tag"; else echo "BUILD FAILED $tag (see $S/$tag.build.log)"; fi ) &
done < "$LIST"
wait
