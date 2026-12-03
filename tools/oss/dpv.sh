#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# hamsternz/DisplayPort_Verilog (MIT: an open DisplayPort source with AUX / EDID / DPCD, link training, scrambler and a video test stream) against
# our DisplayPort sink and checker (crates/dp-carc DpSink): clone at the pinned commit, build under Carcilator with tools/oss/rtl/tb_dpv.sv (the
# design's top level with its Artix-7 GTP transceiver bank replaced by the symbol-level adapter of the bench). The design is unmodified except for the
# one configuration edit its README prescribes (src/test_streams/test_source.v names the test stream module: 800x600 RGB 4:4:4 on 2 lanes instead of
# the 3840x2160 YCbCr 4:2:2 stream, which would need 10 M symbol clocks per frame), done on a copy in the output directory.
# Results: docs/ref/oss-dpv.md.
# Usage: tools/oss/dpv.sh [out dir]      Prints `OSS dpv: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 3000).
set -eu
. "$(dirname "$0")/common.sh"
PIN=3d509d41c07a151704f3e7135a032d16d9b6a0b1
OUT=${1:-$OSS/out/dpv}
oss_clone dpv https://github.com/hamsternz/DisplayPort_Verilog "$PIN"
SRC=$OSS/dpv/src
oss_shell_crates dp-carc
mkdir -p "$OUT/src"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/dp/gen_shell.py" --out "$OUT/shell.sv"
# the one configuration edit: the stream the test source wraps
sed -e 's|^//\(test_source_800_600_RGB_444_ch2 i_test_source(\)|\1|' -e 's|^\(test_source_3840_2180_YCC_422_ch2 i_test_source(\)|//\1|' "$SRC/test_streams/test_source.v" > "$OUT/src/test_source.v"
n=$(grep -c "^test_source_800_600_RGB_444_ch2 i_test_source(" "$OUT/src/test_source.v" || true)
m=$(grep -c "^test_source_3840_2180_YCC_422_ch2 i_test_source(" "$OUT/src/test_source.v" || true)
[ "$n" = 1 ] && [ "$m" = 0 ] || { echo "test_source.v: the stream instance was not switched exactly once ($n, $m)"; exit 1; }
FILES=$(ls "$SRC"/auxch/*.v "$SRC"/idle_pattern_inserter.v "$SRC"/insert_training_pattern.v "$SRC"/main_stream_processing.v "$SRC"/scrambler_all_channels.v \
  "$SRC"/scrambler_reset_inserter.v "$SRC"/skew_channels.v "$SRC"/test_streams/*.v | grep -v "/test_streams/test_source.v$")
fail=0
# cfg: name, extra carcilator args, the checker rules the run must show (the documented findings of docs/ref/oss-dpv.md)
for cfg in ${CFGS:-caps tps12 dp11 dp11v}; do
  VIDEO=0
  case $cfg in
    caps)  G="";            EXPECT="DP-A2 DP-D5 DP-L11 DP-L6 DP-M6" ;;
    tps12) G="-GTPS34=0";   EXPECT="DP-A2 DP-D5 DP-L6 DP-M6" ;;
    # a DPCD 1.1 sink without enhanced framing (the design never uses it): training, then the idle pattern in the default framing (docs/ref/oss-dpv.md)
    dp11)  G="-GTPS34=0 -GDPCD_REV=17 -GENH_FRAME=0"; EXPECT="DP-A2 DP-L6 DP-M6" ;;
    # the same link carrying the design's 800x600 video: the sink judges the stream (framing, MSA, scrambling) and compares every received frame with the stream documented in the
    # design's source (MSA fields, 800 x 600 pixels of CCh); at least one frame must arrive and match
    dp11v) G="-GTPS34=0 -GDPCD_REV=17 -GENH_FRAME=0 -GFRAMES=2 -GFOREIGN=1 -GWATCH_MS=120"; EXPECT="DP-A2 DP-L6 DP-M11 DP-M6 DP-M7"; VIDEO=1 ;;
    *) echo "unknown config $cfg"; exit 2 ;;
  esac
  export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR_BASE:-$CARCILATOR_TARGET_ROOT/oss-dpv}-$cfg
  cd "$OUT"
  # shellcheck disable=SC2086
  taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} $G -Mdir obj_$cfg --top-module tb -Wno-fatal \
    "$OUT/shell.sv" $FILES "$OUT/src/test_source.v" "$HERE/tools/oss/rtl/tb_dpv.sv" --rust-dep dp-carc="$HERE/crates/dp-carc" > build_$cfg.log 2>&1 \
    || { tail -40 build_$cfg.log; echo "OSS dpv: FAIL (build $cfg)"; exit 1; }
  set +e
  timeout "${RUN_TIMEOUT:-3000}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj_$cfg/Vtb +DP_SETTLE=${DP_SETTLE:-60000} > run_$cfg.log 2>&1
  rc=$?
  set -e
  got=$(grep -h "^DP RULES" run_$cfg.log | sed -E 's/^DP RULES \[[^]]*\] ?//')
  echo "--- $cfg (rc=$rc) rules: [$got] expected: [$EXPECT]"
  grep -E "^DP E2E" run_$cfg.log | cut -c1-400
  # the sink must have trained the link (trainings_ok >= 1) and its only complaints are the documented rules
  tr_ok=$(grep -h "^DP E2E" run_$cfg.log | sed -nE 's/.*trainings_ok=([0-9]+).*/\1/p')
  if [ $rc -ne 0 ] || [ "$got" != "$EXPECT" ] || [ "${tr_ok:-0}" -lt 1 ]; then fail=1; fi
  if [ "$VIDEO" = 1 ]; then
    # the video itself: frames received, none differing from the documented stream (a frame mismatch is reported in front of the violation count)
    fr=$(grep -h "^DP E2E" run_$cfg.log | sed -nE 's/.*[( ]frames=([0-9]+).*/\1/p')
    if [ "${fr:-0}" -lt 1 ] || grep -hE "^DP E2E" run_$cfg.log | grep -qE "differs from the expected|pixel \(|frame has|has [0-9]+ pixels"; then echo "video: frames=${fr:-0} or a frame differs from the documented stream"; fail=1; fi
  fi
done
if [ $fail -eq 0 ]; then echo "OSS dpv: PASS"; else echo "OSS dpv: FAIL"; exit 1; fi
