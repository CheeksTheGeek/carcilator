#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# G-TL under Carcilator: build and run pio_smoke (rtl/pcie4_pio) and dma_e2e (rtl/pcie4_ref_ep) at the given widths with the
# CHK-TL checker on, plus the address-aligned configurations (every width: CQ/CC/RQ/RC address-aligned; 512: CQ/CC address-aligned
# with RC straddle on the Dword-aligned RQ/RC pair), the MSI-X pending-bit program msix_pba (width 64, same binary as its dma_e2e
# run) and the FLR guard (an application that never pulses cfg_flr_done must end the run with PCIE4: FAIL and the reason);
# prints each run's PCIE4/CHK-TL result lines and exits non-zero if any run did not PASS (or, for the FLR guard, did not FAIL as
# expected).
# Usage: tools/pcie4/run_all.sh <scratch dir> [widths...]   (default widths: 64 128 256)
# Env: PCIE4_EXTRA=1 adds the job `64nomsi` (width 64; MSI capability off, cfg_interrupt_msi_int left unconnected: no TL7 error).
# Env: STRADDLE=1 adds the straddled runs (pcie4_w512_straddle_refep.json: CQ + RC 4-TLP straddle,
#      pcie4_w512_straddle2_refep.json: CQ + RC 2-TLP + CC/RQ straddle, pcie4_w512_outstrad_refep.json: CC/RQ output straddle only,
#      pcie4_w256_straddle_refep.json: RC 256 straddle; pio_smoke on pcie4_w512_straddle.json: CQ straddle decode, and on
#      pcie4_w512_straddle2.json: CQ + CC straddle). Every job whose CC / RQ straddle is enabled must show beats carrying two TLPs on
#      that interface (the core's `PCIE4: straddle coverage:` line: CC / RQ > 0), or the run fails.
#      STRADDLE=only runs only those. CPUS (default 1-2).
#      PCIE4_PATH=fast|composed (default composed): the transport of decision TL2 (+PCIE4_PATH at run time, also for the
#      self-profile training run; the fast path's own build dirs end in _fast). PCIE4_ARGS: more plusargs for the run (e.g.
#      "+PCIE4_FAST_LATENCY=40 +PCIE4_FAST_CREDITS=4,32,2,4,4,32"). PCIE4_BUILD_TARGET: a Carcilator target dir prefix
#      (default: build.sh's), PCIE4_TMPDIR: TMPDIR for the builds.
# (Carcilator's self-profile trains each model with the run's own host program: the model reads +PCIE4_HOST from Rust, which
# Carcilator cannot see in the SV, so without --self-profile-args the training run has no host program.)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
WIDTHS=${*:-64 128 256}
STRADDLE=${STRADDLE:-0}
PSEL=${PCIE4_PATH:-composed}
case "$PSEL" in composed) SFX="" ;; fast) SFX=_fast ;; *) echo "PCIE4_PATH=$PSEL: want fast or composed"; exit 2 ;; esac
PARGS="+PCIE4_PATH=$PSEL ${PCIE4_ARGS:-}"
# PCIE4_NO_SELF_PROFILE=1: build with --no-self-profile instead of training on the run (same model, no PGO)
# job = app:config:program:tag[:options]; options (comma separated): reuse=<tag> (run the binary of that tag's job, which must have
# run before), tb=<gen_tb args> (a different testbench: its own build), args=<plusargs for the run>, cov=cc|rq|ccrq (output straddle
# coverage required), fail=<text> (the run must fail with `PCIE4: FAIL` and the text in the log; the FLR guard job gives the guard
# a bound well below the host program's own timeout so that it is the guard that reports)
JOBS=()
if [ "$STRADDLE" != only ]; then
  for w in $WIDTHS; do
    JOBS+=("pio:pcie4_w$w.json:pio_smoke:$w" "ref_ep:pcie4_w${w}_refep.json:dma_e2e:$w")
    [ -f "$HERE/tools/pcie4/samples/pcie4_w${w}_addr_refep.json" ] && JOBS+=("ref_ep:pcie4_w${w}_addr_refep.json:dma_e2e:${w}a")
    [ "$w" = 512 ] && JOBS+=("ref_ep:pcie4_w512_cqaddr_rcst_refep.json:dma_e2e:512ar")
    # MSI capability off and cfg_interrupt_msi_int left unconnected (Z), as verilog-pcie's MSI-X-only example leaves it: no TL7 error
    [ "$w" = 64 ] && [ "${PCIE4_EXTRA:-0}" = 1 ] && JOBS+=("pio:pcie4_w64_nomsi.json:pio_smoke:64nomsi:tb=--float cfg_interrupt_msi_int")
    [ "$w" = 64 ] && JOBS+=("ref_ep:pcie4_w64_refep.json:msix_pba:64m:reuse=64"
                            "ref_ep:pcie4_w64_refep.json:flr_only:64f:tb=--no-flr-done,args=+PCIE4_FLR_TIMEOUT=5000,fail=within 5000 user_clk")
  done
fi
if [ "$STRADDLE" = 1 ] || [ "$STRADDLE" = only ]; then
  JOBS+=("ref_ep:pcie4_w512_straddle_refep.json:dma_e2e:512s" "ref_ep:pcie4_w512_straddle2_refep.json:dma_e2e:512s2:cov=ccrq"
         "ref_ep:pcie4_w512_outstrad_refep.json:dma_e2e:512o:cov=ccrq" "ref_ep:pcie4_w256_straddle_refep.json:dma_e2e:256s"
         "pio:pcie4_w512_straddle.json:pio_smoke:512ps" "pio:pcie4_w512_straddle2.json:pio_smoke:512ps2:cov=cc")
fi
fail=0
declare -A DIRS
for t in "${JOBS[@]}"; do
  IFS=: read -r app cfg prog w opts <<< "$t"
  d=$S/$prog$w$SFX
  reuse=""; tb=""; cov=""; want_fail=""; jargs=""
  IFS=, read -ra O <<< "${opts:-}"
  for o in "${O[@]:-}"; do
    case "$o" in reuse=*) reuse=${o#reuse=} ;; tb=*) tb=${o#tb=} ;; cov=*) cov=${o#cov=} ;; args=*) jargs=${o#args=} ;; fail=*) want_fail=${o#fail=} ;; esac
  done
  if [ -n "$reuse" ]; then
    b=${DIRS[$reuse]:-}
    if [ -z "$b" ] || [ ! -x "$b/obj/Vtb" ]; then echo "[$prog $w $PSEL] BINARY OF JOB $reuse NOT AVAILABLE"; fail=1; continue; fi
    d=$b
    log=$S/$prog$w$SFX.run.log
  else
    DIRS[$w]=$d
    SPARGS=(--self-profile-args "+PCIE4_HOST=$prog $PARGS")
    [ -n "${PCIE4_NO_SELF_PROFILE:-}" ] && SPARGS=(--no-self-profile)
    log=$d/run.log
    [ -n "${PCIE4_BUILD_TARGET:-}" ] && export CARCILATOR_TARGET_DIR=$PCIE4_BUILD_TARGET-$prog$w$SFX
    [ -n "${PCIE4_TMPDIR:-}" ] && { mkdir -p "$PCIE4_TMPDIR"; export TMPDIR=$PCIE4_TMPDIR; }
    if ! TB_ARGS="$tb" timeout 3000 "$HERE/tools/pcie4/build.sh" "$HERE/tools/pcie4/samples/$cfg" "$app" "$d" \
        "${SPARGS[@]}" > "$d.build.log" 2>&1; then
      echo "[$prog $w $PSEL] BUILD FAILED (see $d.build.log)"; fail=1; continue
    fi
  fi
  (cd "$d" && timeout 1800 taskset -c "${CPUS:-1-2}" ./obj/Vtb +PCIE4_HOST=$prog $PARGS $jargs +PCIE4_CHECK > "$log" 2>&1)
  rc=$?
  echo "[$prog $w $PSEL] exit $rc"
  grep -E '^(PCIE4: (PASS|FAIL|straddle coverage)|CHK-TL: (PASS|FAIL))|X/Z|enumerated' "$log" | sed 's/^/    /'
  # the binary is the one built from this config: the enumerated device ID is the config's PF0_DEVICE_ID
  dev=$(python3 -I -c "import json,sys; print(json.load(open(sys.argv[1]))['PF0_DEVICE_ID'].lower())" "$HERE/tools/pcie4/samples/$cfg")
  grep -q "enumerated 10ee:$dev," "$log" || { echo "    (device ID is not $dev: not this config's model)"; fail=1; }
  if [ -n "$want_fail" ]; then
    # the guard test: the run must end with a failure that names the reason (and must not have passed)
    if [ $rc -ne 0 ] && grep -q '^PCIE4: FAIL' "$log" && grep -q "^PCIE4: FAIL.*$want_fail" "$log" && ! grep -q '^PCIE4: PASS' "$log"; then
      echo "    (expected failure with reason '$want_fail': seen)"
    else
      echo "    (expected a failure naming '$want_fail': NOT seen)"; fail=1
    fi
    continue
  fi
  grep -q '^PCIE4: PASS' "$log" && grep -q '^CHK-TL: PASS' "$log" && [ $rc -eq 0 ] || fail=1
  if [ -n "$cov" ]; then
    line=$(grep -E '^PCIE4: straddle coverage:' "$log" | tail -1)
    cc=$(sed -n 's/.* CC \([0-9]*\) RQ.*/\1/p' <<< "$line"); rq=$(sed -n 's/.* RQ \([0-9]*\).*/\1/p' <<< "$line")
    case "$cov" in
      cc)   [ "${cc:-0}" -gt 0 ] || { echo "    (no CC beat carried two TLPs: the output straddle was not exercised)"; fail=1; } ;;
      ccrq) { [ "${cc:-0}" -gt 0 ] && [ "${rq:-0}" -gt 0 ]; } || { echo "    (CC/RQ beats carrying two TLPs: CC ${cc:-0} RQ ${rq:-0}; both must be > 0)"; fail=1; } ;;
    esac
  fi
done
exit $fail
