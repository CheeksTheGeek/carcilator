#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every usbclass end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/usbclass/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usbclass/out), CPUS (default 1-15,17-31), RUN_TIMEOUT (per run, default 600 s),
#      SKIP_BUILD=1 (use the built models in OUT_ROOT), SEEDS (sweep length, default 20).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "UCLS E2E PASS" line, no VIOLATION line, and every counter named in the 4th field positive
#   FAIL:<IDS>      "UCLS E2E FAIL" and the line "UCLS RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the
#                   injected defect was caught by its own rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" (the expected and the observed sets agree) or "MISMATCH" with both, and the script ends with a count.
# The seed sweep runs every PASS configuration SEEDS times with +UC_SEED=1..SEEDS (the seed changes sizes, data and class parameters;
# the PASS line prints it).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usbclass/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
CPUS=${CPUS:-1-15,17-31}
SEEDS=${SEEDS:-20}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters
CONFIGS=(
  "oss_cdc|"
  "oss_cdc_hs|-G HS=1"
  "oss_uvc|-G HS=1"
  "oss_fs_serial|-G FUNC=1"
  "oss_fs_serial2|-G FUNC=2"
  "oss_fs_camera|-G FUNC=3"
  "oss_fs_disk|-G FUNC=4"
  "oss_fs_keyboard|-G FUNC=5"
  "oss_fs_audio|-G FUNC=6"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated key names; empty: none)
# oss_cdc: ultraembedded/core_usb_cdc @ d61b43f. Its README: "will ignore encap, line state and line coding change requests" (ACM-5
# reports exactly that); the descriptors announce Set_Line_Coding / Get_Line_Coding (D1), and unknown class requests are ACKed (CDC-6).
RUNS=(
  "oss_cdc|PASS|+UC_FLAGS=1|bytes"
  "oss_cdc|FAIL:ACM-5||"
  "oss_cdc|FAIL:ACM-4|+UC_FLAGS=1 +UC_HFAULT=1"
  "oss_cdc|FAIL:ACM-6|+UC_FLAGS=1 +UC_HFAULT=2"
  "oss_cdc|FAIL:ACM-3|+UC_FLAGS=1 +UC_HFAULT=3"
  "oss_cdc|FAIL:CDC-6|+UC_FLAGS=1 +UC_HFAULT=4"
  "oss_cdc|FAIL:ACM-6|+UC_FLAGS=1 +UC_HFAULT=5"
  "oss_cdc_hs|PASS|+UC_FLAGS=1|bytes"
  "oss_cdc_hs|FAIL:ACM-5||"
  "oss_cdc_hs|FAIL:ACM-4|+UC_FLAGS=1 +UC_HFAULT=1"
  "oss_cdc_hs|FAIL:ACM-6|+UC_FLAGS=1 +UC_HFAULT=2"
  "oss_cdc_hs|FAIL:ACM-3|+UC_FLAGS=1 +UC_HFAULT=3"
  "oss_cdc_hs|FAIL:CDC-6|+UC_FLAGS=1 +UC_HFAULT=4"
  "oss_uvc|FAIL:UTMI-U1,UVC-11,UVC-6,UVC-7|+UC_FLAGS=8|"
  "oss_fs_serial|FAIL:ACM-4,CDC-1,USB-D6||"
  "oss_fs_serial|FAIL:CDC-1,USB-D6|+UC_FLAGS=1|"
  "oss_fs_serial|FAIL:ACM-4,CDC-1,USB-D6|+UC_FLAGS=1 +UC_HFAULT=1|"
  "oss_fs_serial|FAIL:ACM-6,CDC-1,USB-D6|+UC_FLAGS=1 +UC_HFAULT=2|"
  "oss_fs_serial|FAIL:ACM-3,CDC-1,USB-D6|+UC_FLAGS=1 +UC_HFAULT=3|"
  "oss_fs_serial|FAIL:CDC-1,CDC-6,USB-D6|+UC_FLAGS=1 +UC_HFAULT=4|"
  "oss_fs_serial|FAIL:ACM-6,CDC-1,USB-D6|+UC_FLAGS=1 +UC_HFAULT=5|"
  "oss_fs_serial2|FAIL:CDC-1,USB-D6|+UC_FLAGS=1|"
  "oss_fs_serial2|FAIL:CDC-1,USB-D6|+UC_FLAGS=33|"
  "oss_fs_camera|FAIL:USB-D6,UVC-2,UVC-4,UVC-6|+UC_FLAGS=8|"
  "oss_fs_disk|FAIL:MSC-4,USB-D6|+UC_FLAGS=6|"
  "oss_fs_disk|FAIL:BOT-10,MSC-4,USB-D6|+UC_FLAGS=4|"
  "oss_fs_keyboard|FAIL:USB-D6|+UC_FLAGS=64|"
  "oss_fs_audio|FAIL:USB-D6||"
  "oss_fs_audio|FAIL:USB-D6|+UC_FLAGS=128|"
)
# oss_fs_*: WangXuan95/FPGA-USB-Device @ ebf0696 (full-speed device cores on raw D+ / D-, run by the pin-level host usb::pins over rtl/usbclass_ref/tb_oss_fs.sv).
# Every function shows USB-D6 (bcdUSB 0110H: a USB 1.1 era descriptor, the checker's rule is for devices designed to 2.0) and the findings in
# docs/ref/usbclass/oss-search.md: CDC-1 (no Header Functional Descriptor), ACM-4 (GET_LINE_CODING answers zeros), UVC-2 / UVC-4 / UVC-6 (camera terminal,
# frame buffer size, GET_LEN), MSC-4 (no serial number) and BOT-10 (data instead of the CSW in a BOT case). The data paths are verified by the sessions
# (loopback bytes, 2 frames of pixels, 9 blocks written and read back, keyboard reports, 24 audio packets each way).
# oss_uvc: yang151-bit/usb2.0-HS-uvc @ 22e231f (a high-speed UVC camera on UTMI; own stream source in rtl/usbclass_ref/tb_oss_uvc.sv). Findings
# (docs/ref/usbclass/oss-search.md): it streams two 480 x 361 YUY2 frames over high-speed isochronous IN with its own 12-byte payload headers, but it
# answers every class request except GET_CUR of the probe control with a zero-length packet (GET_LEN: UVC-6), answers that GET_CUR with a
# zero-length packet too (UVC-6, and the commit that follows carries no values: UVC-7), and changes DataIn while TXReady is low (UTMI-U1): once it
# clears its header flag before the SIE took header byte 11, so a pixel replaces that SCR byte (UVC-11) and the payload is one pixel late.
# configurations whose PASS run is swept over the seeds: config | plusargs | counters
SWEEP=(
  "oss_cdc|+UC_FLAGS=1|bytes"
  "oss_cdc_hs|+UC_FLAGS=1|bytes"
)

# ---- the SV reference class devices (rtl/usbclass_ref, build config ref_<function>_<speed>, -G FUNC=n): one build per function and
# speed, the PASS run, one run per +FAULT code (each caught by exactly its own rule), and the seed sweep. Faults: uc_<function>.sv.
declare -A REF_FUNC=( [msc]=1 [hid]=2 [ncm]=3 [uac]=5 [uvc]=4 [uvcb]=6 [uvchb]=7 [uachb]=8 )
declare -A REF_NEED=( [msc]=blocks_w [hid]=reports [ncm]=frames [uac]=feedback [uvc]=frames [uvcb]=frames [uvchb]=frames [uachb]=feedback )
declare -A REF_FAULTS=(
  [msc]="1:BOT-10 2:BOT-11 3:BOT-12 4:BOT-13 5:BOT-15 6:BOT-17 7:SCSI-1 8:SCSI-2 9:SCSI-5 10:SCSI-3 11:SCSI-4"
  [hid]="1:HID-9 2:HID-10 3:HID-10 4:HID-11 5:HID-8 6:HID-8 7:HID-12 8:HID-12 9:HID-8"
  [ncm]="1:NCM-6 2:NCM-3 3:NCM-4 4:NCM-5 5:NCM-8 6:NCM-9 7:NCM-2"
  [uac]="1:UAC-7 2:UAC-6 3:UAC-8 4:UAC-8 5:UAC-6"
  [uvc]="1:UVC-6 2:UVC-6 3:UVC-6 4:UVC-9 5:UVC-9 6:UVC-8 7:UVC-10"
  [uvcb]="1:UVC-6 2:UVC-6 3:UVC-6 4:UVC-9 5:UVC-9 6:UVC-8 7:UVC-10"
  [uvchb]="1:UVC-6 2:UVC-6 3:UVC-6 4:UVC-9 5:UVC-9 6:UVC-8"
  [uachb]="1:UAC-7 2:UAC-6 3:UAC-8 4:UAC-8 5:UAC-6"
)
for f in msc hid ncm uac uvc uvcb uvchb uachb; do
  for sp in fs hs; do
    # UVC payloads of the model are high-speed ones
    # the high-bandwidth endpoints exist at high speed only (USB 2.0 5.9.2)
    if { [ "${f:0:3}" = uvc ] || [ "${f: -2}" = hb ]; } && [ "$sp" = fs ]; then continue; fi
    # w: "" the 8-bit UTMI interface (60 MHz), 16 the 16-bit option (30 MHz, usbclass_dev16.sv)
    for w in "" 16; do
      hsarg=""; [ "$sp" = hs ] && hsarg=" -G HS=1"
      [ -n "$w" ] && hsarg="$hsarg -G WIDTH16=1"
      name="ref_${f}_${sp}${w}"
      CONFIGS+=("$name|-G FUNC=${REF_FUNC[$f]}$hsarg")
      RUNS+=("$name|PASS||${REF_NEED[$f]}")
      SWEEP+=("$name||${REF_NEED[$f]}")
      for fc in ${REF_FAULTS[$f]}; do
        RUNS+=("$name|FAIL:${fc#*:}|+FAULT=${fc%%:*}|")
      done
    done
  done
done

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

n_ok=0; n_bad=0

# run_one <config> <expect> <plusargs> <need> : one simulation, outcome check
run_one() {
  local name=$1 expect=$2 pargs=$3 need=$4
  local log="$OUT_ROOT/$name.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" +UC_QUIET $pargs > "$log" 2>&1
  local rules pass fail dog res k v ids
  rules=$(grep -m1 '^UCLS RULES' "$log" | sed 's/^UCLS RULES \[[^]]*\] *//')
  pass=$(grep -c '^UCLS E2E PASS' "$log"); fail=$(grep -c '^UCLS E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
        res="match"
        # the counters named in the 4th field must be positive: a feature that never ran proves nothing
        for k in $(echo "$need" | tr ',' ' '); do
          v=$(grep -m1 '^UCLS E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -le 0 ]; then res="MISMATCH (counter $k='$v', must be > 0)"; break; fi
        done
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  echo "$name $pargs -> expect $expect: $res" | tee -a "$SUMMARY"
  case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)) ;; esac
  grep -m2 -E '^UCLS E2E (PASS|FAIL)' "$log" | sed 's/^/    /' | tee -a "$SUMMARY"
}

for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/usbclass/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    run_one "$name" "$expect" "$pargs" "$need"
  done
  for r in "${SWEEP[@]}"; do
    IFS='|' read -r rc pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    for s in $(seq 1 "$SEEDS"); do
      run_one "$name" PASS "$pargs +UC_SEED=$s" "$need"
    done
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_bad" = 0 ]
