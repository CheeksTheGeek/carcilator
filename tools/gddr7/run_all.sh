#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# E2E-GDDR7 gate under Carcilator. For every (density Gb : tWCK ps) of the matrix one model is built (tools/gddr7/build.sh) and run with the
# reference controller (rtl/gddr7_ref_ctrl/tb_gddr7.sv: power-up, CA training, CSP, MRS, FIFO data training, the 16 limit sequences at their limits,
# random traffic with scoreboard, auto precharge, REFab / REFpb, power-down, self refresh, write CRC and CA parity with one injected error each).
# Every run must print `GDDR7: PASS (...)` and `GDDR7 VIOLATIONS: 0`, and the errors the channel detected (CRC / parity: injected on purpose) must
# equal the number the controller injected. Then the negative runs: +NEG=<id> shortens ONE wait of the limit sequences by one nCK4; the channel must
# report exactly the rule of that sequence.
# Usage: tools/gddr7/run_all.sh <scratch dir>
# Env: MATRIX (default "16:143 12:167 8:200 32:250"), NTXN (default 1500), PD_EVERY, SR_EVERY, NEG_MODEL (default the first matrix entry), RUN_TIMEOUT.
#      LONG=1: also a soak run of every model (+SEED=7 +NTXN=${LONG_NTXN:-100000}, LONG_TIMEOUT s default 14400) that must PASS with VIOLATIONS: 0 and
#      detected == injected errors. SEED_REGRESS=1: the seeds that exposed the controller bugs fixed by the seed sweep must PASS (REGRESS_SEEDS).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1
mkdir -p "$S"
MATRIX=${MATRIX:-"16:143 12:167 8:200 32:250"}
NTXN=${NTXN:-1500}
PD_EVERY=${PD_EVERY:-250}
SR_EVERY=${SR_EVERY:-400}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
NEG_RULES="1:tRCDRD 2:tRCDWR 3:tRAS 4:tRP 5:tRRD 6:tRTPSB 7:tWR 8:tWTRSB 9:tRTW 10:tRFCab 11:tRFCpb 12:tCCDSB 13:tMRD 14:tXP 15:tXS 16:tRREFD 17:LFSR(seed) 18:LFSR(mode) 19:LFSR(mode) 20:LFSR(eyemask) 21:tRCKST2SP 22:tRD2RCKSTOP 23:tRCKSP2ST 24:tRCKSTOP2MRS 25:tRCKSTRT2MRS 26:tRCKSTOP2PDE 27:tRCKSTRT2PDE 28:tRCKSTOP2MR9_12 29:tRCK_ST 30:tRCK_HS 31:tMODRCK 32:tMOD15 33:tRPD 34:tDCC 35:tDQE_POST"
# Device-side RCK waveform defects (+GDDR7_RCK_DEFECT=<n>: the channel drives its RCK waveform one nCK4 beyond limit n; the channel's host-side waveform checks AND the controller's own pin monitor
# (tb_gddr7.sv: it sees only RCK_t and its own command times) must report exactly that rule; the nominal run must not make either report anything)
DEFECT_RULES="1:tRCK2LZ 2:tRCK_ST 3:RCK(ls) 4:tRCK_HS 5:tRCKPST 6:tRCK2HZ 7:tRCK_AON_CATX 8:tRCK_AON_SLX 9:tCATE2RCK 10:tSLXCAT2RCK 11:RCK(catx_stop) 12:RCK(sleep)"
fail=0
DPP_ARGS="+DPP +GDDR7_FEAT=dpp=1"

build() {
  local d=$1; shift
  [ -x "$d/obj/Vtb" ] && return 0
  CPUS=$CPUS timeout 3000 "$HERE/tools/gddr7/build.sh" "$1" "$2" "$d" -G PD_EVERY=$PD_EVERY -G SR_EVERY=$SR_EVERY > "$d.build.log" 2>&1
}

run_pass() {
  local label=$1 d=$2 pass viol det exp
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NTXN=$NTXN ${3:-} > "$d.run.log" 2>&1
  pass=$(grep -m1 '^GDDR7: PASS' "$d.run.log")
  viol=$(grep -m1 '^GDDR7 VIOLATIONS:' "$d.run.log")
  det=$(grep -m1 '^GDDR7 DEVICE-DETECTED:' "$d.run.log" | sed 's/^GDDR7 DEVICE-DETECTED: //')
  exp=$(grep -m1 '^GDDR7 BFM EXPECTED-DETECTIONS:' "$d.run.log" | sed 's/^GDDR7 BFM EXPECTED-DETECTIONS: //')
  if [ -n "$pass" ] && [ "$viol" = "GDDR7 VIOLATIONS: 0" ] && [ "$det" = "$exp" ]; then
    echo "$label: $pass; $viol; detected errors == injected ($det)"
  else
    echo "$label: FAILED: ${pass:-no PASS line}; ${viol:-no VIOLATIONS line}; detected '$det' injected '$exp' (see $d.run.log)"; fail=1
  fi
}

run_neg() {
  local label=$1 d=$2 n=$3 rule=$4 rules
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG=$n > "$d.neg$n.log" 2>&1
  rules=$(grep -o 'GDDR7 [A-Za-z_()0-9]* violated' "$d.neg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  if [ "$rules" = "$rule " ]; then
    echo "negative $label NEG=$n $rule: reported exactly $rules: $(grep -m1 'GDDR7 VIOLATION' "$d.neg$n.log" | cut -c1-200)"
  else
    echo "negative $label NEG=$n $rule: WRONG rule set: '$rules' (see $d.neg$n.log)"; fail=1
  fi
}

run_defect() {
  local label=$1 d=$2 n=$3 rule=$4 rules tbrules
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +GDDR7_RCK_DEFECT="$n" > "$d.defect$n.log" 2>&1
  rules=$(grep -o 'GDDR7 [A-Za-z_()0-9]* violated' "$d.defect$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  tbrules=$(grep -o 'GDDR7 TB-RCK [A-Za-z_()0-9]* violated' "$d.defect$n.log" | sort -u | awk '{print $3}' | tr '\n' ' ')
  if [ "$rules" = "$rule " ] && [ "$tbrules" = "$rule " ]; then
    echo "RCK defect $label #$n $rule: the channel's checks and the controller's pin monitor both report exactly $rules: $(grep -m1 'GDDR7 VIOLATION' "$d.defect$n.log" | cut -c1-200)"
  else
    echo "RCK defect $label #$n $rule: WRONG rule set: channel '$rules' controller monitor '$tbrules' (see $d.defect$n.log)"; fail=1
  fi
}

run_feat_neg() {
  local tag=$1 args=$2 d=$3 n=$4 rule=$5 rules
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG=$n $args > "$d.${tag}neg$n.log" 2>&1
  rules=$(grep -o 'GDDR7 [A-Za-z_()0-9]* violated' "$d.${tag}neg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  if [ "$rules" = "$rule " ]; then
    echo "negative $tag NEG=$n $rule: reported exactly $rules: $(grep -m1 'GDDR7 VIOLATION' "$d.${tag}neg$n.log" | cut -c1-200)"
  else
    echo "negative $tag NEG=$n $rule: WRONG rule set: '$rules' (see $d.${tag}neg$n.log)"; fail=1
  fi
}

first=""
for m in $MATRIX; do
  dens=${m%%:*}; tw=${m##*:}
  d=$S/d${dens}_w${tw}
  [ -z "$first" ] && first=$d
  if ! build "$d" "$dens" "$tw"; then echo "$dens Gb tWCK $tw ps: BUILD FAILED (see $d.build.log)"; fail=1; continue; fi
  run_pass "$dens Gb tWCK $tw ps" "$d"
  if [ "${LONG:-0}" = 1 ]; then RUN_TIMEOUT=${LONG_TIMEOUT:-14400} run_pass "$dens Gb tWCK $tw ps long" "$d" "+SEED=7 +NTXN=${LONG_NTXN:-100000}"; fi
done
# NRZ data (tWCK 500 ps = 2 GHz, the NRZ limit): Info Read, FIFO and LFSR data training, random traffic with the 32 beat bursts and the scoreboard
if [ "${SKIP_NRZ:-0}" != 1 ]; then
  d=$S/nrz_d16_w500
  if [ -x "$d/obj/Vtb" ] || { CPUS=$CPUS timeout 3000 "$HERE/tools/gddr7/build.sh" 16 500 "$d" -G PD_EVERY=$PD_EVERY -G SR_EVERY=$SR_EVERY -G NRZ=1 > "$d.build.log" 2>&1; }; then
    run_pass "NRZ 16 Gb tWCK 500 ps" "$d"
    # SEV2ERR / DQE_HZ (MR5 OP9 / OP10, 2.11): the uncorrectable code word of the injected error is read in NRZ mode with the severity on ERR and DQE in High-Z
    run_pass "NRZ SEV2ERR / DQE_HZ" "$d" "+SEV2ERR +GDDR7_FEAT=inject=7:48:2:2"
    run_pass "DPP (NRZ)" "$d" "$DPP_ARGS"
    if [ "${SKIP_NEG:-0}" != 1 ]; then
      for r in "71:MR(combination)" "72:MR(combination)"; do run_feat_neg sev2err "+SEV2ERR +GDDR7_FEAT=inject=7:48:2:2" "$d" "${r%%:*}" "${r##*:}"; done
    fi
  else echo "NRZ 16 Gb tWCK 500 ps: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
# SEED_REGRESS=1: seeds that found controller bugs of the seed sweep (+SEED=<n>, default 1500 transactions, the 12 Gb / tWCK 167 ps model): REFpb followed
# by an early PREab (tRFCpb), PDE soon after WRA (tWRPDE), REFab / PDE / SRE while an auto precharge was still running (tRP, STATE). Each must PASS cleanly.
if [ "${SEED_REGRESS:-0}" = 1 ]; then
  d=$S/d12_w167
  if [ -x "$d/obj/Vtb" ] || build "$d" 12 167; then
    for sd in ${REGRESS_SEEDS:-2 20 23 28 34}; do run_pass "seed regression +SEED=$sd" "$d" "+SEED=$sd"; done
  else echo "seed regression: BUILD FAILED (see $d.build.log)"; fail=1; fi
fi
# Auto ECS (JESD239F 7.2.6): one run with the ECS scenario of tb_gddr7.sv (+ECS) on the first model; the device is told to log UE count / column, to scrub banks 0-5 x rows 0-3 and a
# tECSint of 20 us (test scale of Table 112), and to carry the injected array errors (bank 5: 9 single bit errors in row 0, 2 double bit errors in rows 1 and 2). The channel's ECC summary
# must show exactly the 9 corrected and the 2 uncorrectable code words the scrub found.
ECS_FEAT="ecs_ue_count=1,ecs_ue_col=1,ecs_scan=6x4,ecs_interval=20000000,inject=5:0:0:1+5:0:1:1+5:0:2:1+5:0:3:1+5:0:4:1+5:0:5:1+5:0:6:1+5:0:7:1+5:0:8:1+5:1:5:2+5:2:9:2"
ECS_ARGS="+ECS +ECS_INT_PS=20000000 +GDDR7_FEAT=$ECS_FEAT"
ECS_NEG_RULES="41:tECSint 42:ECS(mr) 43:tSLX_ECS 44:tCSP2IRD_ECS 45:tREFPDE"
run_ecs_neg() {
  local d=$1 n=$2 rule=$3 rules
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$d/obj/Vtb" +NEG=$n $ECS_ARGS > "$d.ecsneg$n.log" 2>&1
  rules=$(grep -o 'GDDR7 [A-Za-z_()0-9]* violated' "$d.ecsneg$n.log" | sort -u | awk '{print $2}' | tr '\n' ' ')
  if [ "$rules" = "$rule " ]; then
    echo "negative ECS NEG=$n $rule: reported exactly $rules: $(grep -m1 'GDDR7 VIOLATION' "$d.ecsneg$n.log" | cut -c1-200)"
  else
    echo "negative ECS NEG=$n $rule: WRONG rule set: '$rules' (see $d.ecsneg$n.log)"; fail=1
  fi
}
if [ "${SKIP_ECS:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "Auto ECS" "$first" "$ECS_ARGS"
  if grep -q '^GDDR7 ECC: corrected 9 uncorrectable 2$' "$first.run.log"; then echo "Auto ECS: the scrub corrected 9 and found 2 uncorrectable code words (ECC summary)"; else echo "Auto ECS: WRONG ECC summary: $(grep -m1 '^GDDR7 ECC' "$first.run.log") (see $first.run.log)"; fail=1; fi
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in $ECS_NEG_RULES; do run_ecs_neg "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# hPPR (JESD239F 7.7): a run with +HPPR (the repair at the initialisation rate, then RESET_n and a new power-up whose IRA 25 / 26 show the used resource): the device has
# resources in every bank but bank 9 and tPGM = 10 us (test scale of the 2 s).
HPPR_ARGS="+HPPR +HPPR_TPGM_PS=10000000 +GDDR7_FEAT=hppr=fdff,hppr_tpgm=10000000"
HPPR_NEG_RULES="46:tPGM 47:tPGM_Exit 48:tPGMPST 49:hPPR(guard) 50:hPPR(seq) 51:hPPR(state) 52:hPPR(resource) 53:hPPR(reset) 54:fWCKPGM"
if [ "${SKIP_HPPR:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "hPPR" "$first" "$HPPR_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in $HPPR_NEG_RULES; do run_feat_neg hppr "$HPPR_ARGS" "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# Refresh management (JESD239F 6.13): RAA counts, RAAMMT, ARFM levels, DRFM, tABREF (+RFM), the device with the adaptive levels A - C
RFM_ARGS="+RFM +GDDR7_FEAT=arfm=0:0:0+3:1:1+6:3:0"
RFM_NEG_RULES="61:RAAMMT 62:RAA(arfm) 63:tDRFM 64:DRFM(rate) 65:tABREF"
if [ "${SKIP_RFM:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "refresh management" "$first" "$RFM_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in $RFM_NEG_RULES; do run_feat_neg rfm "$RFM_ARGS" "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# CSP feedback (7.6): a sleep exit with ERR = 0 until the CSP is acknowledged, a CSP with a parity error and its retry (+CSPFB)
CSPFB_ARGS="+CSPFB"
if [ "${SKIP_CSPFB:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "CSP feedback" "$first" "$CSPFB_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in "73:CSP(retry)" "74:tCAPAR2CSP"; do run_feat_neg cspfb "$CSPFB_ARGS" "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# ECC engine test mode (7.3): error vectors and the outcome of the engine (+ECCTM)
ECCTM_ARGS="+ECCTM"
if [ "${SKIP_ECCTM:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "ECC engine test mode" "$first" "$ECCTM_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in "81:ECC_TM(cmd)" "82:ECC_TM(seq)" "83:ECC_TM(addr)"; do run_feat_neg ecctm "$ECCTM_ARGS" "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# CA interval oscillator (5.2 / 5.5.2): start, stop, the count through IRA 40 - 42 (+CAOSC)
CAOSC_ARGS="+CAOSC"
if [ "${SKIP_CAOSC:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "CAOSC" "$first" "$CAOSC_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in "91:tCAOSCO" "92:tCAOSCINT"; do run_feat_neg caosc "$CAOSC_ARGS" "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# Hibernate, Self Refresh Sleep time, sleep exit after a WCK frequency change (retune), DVS (+SLEEPX)
SLEEPX_ARGS="+SLEEPX"
if [ "${SKIP_SLEEPX:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "sleep refinements" "$first" "$SLEEPX_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in "101:tHSLEEP" "102:tXHP" "103:tXSH" "104:tSRFSLP" "105:tSLXFC" "106:tVS"; do run_feat_neg sleepx "$SLEEPX_ARGS" "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# Self Refresh with TR = H (6.14 Table 103): MRS, Info Read, FIFO data training, CATE in Self Refresh, tSRE2LDFF / tSRE2RDTR / tSRE2WRTR (+SRTR)
SRTR_ARGS="+SRTR"
if [ "${SKIP_SRTR:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "Self Refresh TR = H" "$first" "$SRTR_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in "131:SR(TR)" "132:tSRE2LDFF" "133:tSRE2RDTR" "134:tSRE2WRTR"; do run_feat_neg srtr "$SRTR_ARGS" "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# FD_FLAG / postponed MR10 - MR15 / WCK frequency stability outside sleep (+FDWCK)
FDWCK_ARGS="+FDWCK"
if [ "${SKIP_FDWCK:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "FD_FLAG / WCK" "$first" "$FDWCK_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then for r in "121:WCK(fchange)" "122:FD_FLAG(pending)" "123:FD_FLAG(MR12)" "124:FD_FLAG(CAPAR)"; do run_feat_neg fdwck "$FDWCK_ARGS" "$first" "${r%%:*}" "${r##*:}"; done; fi
fi
# Data Path Protection (7.8): the device with dpp=1 (+DPP) in the PAM3 model and in the NRZ model; NEG 111 / 112 without the feature
if [ "${SKIP_DPP:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  run_pass "DPP (PAM3)" "$first" "$DPP_ARGS"
  if [ "${SKIP_NEG:-0}" != 1 ]; then
    run_feat_neg dpp "$DPP_ARGS" "$first" 111 "MR(combination)"
    run_feat_neg dpp "+DPP" "$first" 112 "MR(combination)"
  fi
fi
if [ "${SKIP_NEG:-0}" != 1 ] && [ -x "$first/obj/Vtb" ]; then
  d=${NEG_MODEL:-$first}
  for r in $NEG_RULES; do run_neg "controller" "$d" "${r%%:*}" "${r##*:}"; done
  for r in $DEFECT_RULES; do run_defect "device" "$d" "${r%%:*}" "${r##*:}"; done
fi
exit $fail
