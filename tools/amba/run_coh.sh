#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run the coherent-system (ACE, CHI) end-to-end testbenches under Carcilator and check the outcome lines.
# Usage: tools/amba/run_coh.sh [name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/amba/out-coh), CPUS (default 1-2, also used for the run), RUN_TIMEOUT,
#      AMBA_TARGET_ROOT / AMBA_TARGET_PREFIX / TMPDIR / CARC / CARC_SRC (see build.sh).
# A clean run passes when "AMBA E2E PASS" is present, no VIOLATION / SCOREBOARD / "AMBA E2E FAIL" / STALLED line is, and the NEED
# pattern (the monitor's CLEAN line says the RTL manager completed operations: rtl_ops > 0) is. A fault run is its clean twin's binary plus
# one flag (+AMBA_FAULT=n) and passes only when "AMBA E2E FAIL" is present, "AMBA E2E PASS" is absent AND the expected rule ID /
# scoreboard line of that defect is in the log; a run that ends in a timeout does not count as "caught". Fault runs need their twin
# built first (the default order does that; with names given, list the twin too).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/amba/out-coh}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
CPUS=${CPUS:-1-2}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

ACE_RTL="--topology acesys --n-cached 3 --n-lite 2 --n-lines 8 --store-lines 5 --n-ops 3000"
ACE_MODEL="--topology acemodel --n-cached 3 --n-lite 2 --n-lines 8 --store-lines 5 --n-ops 3000"
ACE_HOT="--topology acesys --n-cached 4 --n-lite 1 --n-lines 5 --store-lines 3 --n-ops 3000 --issue-pct 60 --set mgr0.SEED=99"
ACE_X="--topology acesys --n-cached 3 --n-lite 2 --n-lines 8 --store-lines 5 --n-ops 3000 --xdata"
ACE_XNEED='rtl_ops=[1-9][0-9]*.*rtl_checked=\[[1-9][0-9]*(, [1-9][0-9]*)*\].*x_beats\(w,r,cd\)=\[[1-9][0-9]*, [1-9][0-9]*, [1-9][0-9]*\]'
ACE_DVMNEED='rtl_ops=[1-9][0-9]*.*dvm=[1-9][0-9]*/[1-9][0-9]*'
ACE_BARNEED='events=[1-9][0-9]*.*bar=[1-9][0-9]*'
ACE_EXNEED='rtl_ops=[1-9][0-9]*.*rtl_checked=\[[1-9][0-9]*(, [1-9][0-9]*)*\].*excl=[1-9][0-9]*/[1-9][0-9]*'
CHI_NEED_DMT='dmt=[1-9][0-9]* dct=[0-9]+ dwt=[0-9]+ rtl_ops=\[[1-9][0-9]*(, [1-9][0-9]*)*\].*rtl_checked=\[[1-9][0-9]*'
CHI_NEED_DCT='dmt=[0-9]+ dct=[1-9][0-9]* dwt=[0-9]+ rtl_ops=\[[1-9][0-9]*(, [1-9][0-9]*)*\].*rtl_checked=\[[1-9][0-9]*'
CHI_NEED_DWT='dmt=[0-9]+ dct=[0-9]+ dwt=[1-9][0-9]* rtl_ops=\[[1-9][0-9]*(, [1-9][0-9]*)*\].*rtl_checked=\[[1-9][0-9]*'
CHI_RTL="--topology chisys --n-cached 3 --n-lines 9 --store-lines 6 --n-ops 3000"
CHI_2="--topology chisys --n-cached 2 --n-lines 6 --store-lines 4 --n-ops 2500 --issue-pct 50 --set hn.SEED=5 --set rni.SEED=11"
CHI_X="--topology chisys --n-cached 2 --n-lines 8 --store-lines 5 --n-ops 2500 --xdata"
CHI_RNF="--topology chisys --n-cached 2 --n-rtl-rnf 1 --n-lines 8 --store-lines 5 --n-ops 2500"
CHI_RNF2="--topology chisys --n-cached 1 --n-rtl-rnf 2 --n-lines 6 --store-lines 4 --n-ops 2500 --issue-pct 50 --set hn.SEED=5"
CHI_RNF_FWD="--topology chisys --n-cached 2 --n-rtl-rnf 1 --n-lines 8 --store-lines 5 --n-ops 2500 --rtl-fwd"
CHI_NEED='rtl_ops=\[[1-9][0-9]*(, [1-9][0-9]*)*\].*rtl_checked=\[[1-9][0-9]*'
CHI_NEED_EXCL="$CHI_NEED.*excl=[1-9][0-9]*/[1-9][0-9]*"
CHI_NEED_ATM="$CHI_NEED.*atm=[1-9][0-9]*"
CHI_NEED_DVM="$CHI_NEED.*dvm=[1-9][0-9]*"
CHI_NEED_RDCT="$CHI_NEED.*rtl_dct=[1-9][0-9]*"
CHI_NEED_RDVM="$CHI_NEED.*rtl_dvm=[1-9][0-9]*"

# name ; PASS or FAIL:<extended regex of the defect's own signature that must be in the log> ; NEED regex of a PASS log ;
#   gen_shell.py options (or twin:<name>, the binary of that clean run) ; plusargs of the run
CONFIGS=(
  "ace_rtl_dma;PASS;rtl_ops=[1-9][0-9]*.*rtl_checked=\\[[1-9][0-9]*(, [1-9][0-9]*)*\\];$ACE_RTL;"
  "ace_rtl_dma_hot;PASS;rtl_ops=[1-9][0-9]*.*rtl_checked=\\[[1-9][0-9]*(, [1-9][0-9]*)*\\];$ACE_HOT;"
  "ace_xdata;PASS;$ACE_XNEED;$ACE_X;"
  "ace_model_lite;PASS;events=[1-9][0-9]*;$ACE_MODEL;"
  "bug_ace_stale;FAIL:SCOREBOARD.*stale;;twin:ace_rtl_dma;+AMBA_FAULT=1"
  "bug_ace_illegal_state;FAIL:VIOLATION ACE ST-6;;twin:ace_rtl_dma;+AMBA_FAULT=2"
  "bug_ace_missing_snoop;FAIL:SCOREBOARD.*single-writer|VIOLATION ACE ST-10;;twin:ace_rtl_dma;+AMBA_FAULT=3"
  "bug_ace_missing_rack;FAIL:VIOLATION ACE ACK-4;;twin:ace_rtl_dma;+AMBA_FAULT=4"
  "bug_ace_x;FAIL:VIOLATION ACE X-1;;twin:ace_rtl_dma;+DMA_FAULT=1"
  "bug_ace_xlost;FAIL:SCOREBOARD.*X-MASK MISMATCH;;twin:ace_xdata;+AMBA_FAULT=5"
  "ace_excl;PASS;$ACE_EXNEED;twin:ace_rtl_dma;+ACE_EXCL=30"
  "bug_ace_excl_monitor;FAIL:VIOLATION ACE EXC-2;;twin:ace_rtl_dma;+ACE_EXCL=30 +AMBA_FAULT=6"
  "bug_ace_excl_okay;FAIL:VIOLATION ACE EXC-1;;twin:ace_rtl_dma;+ACE_EXCL=30 +AMBA_FAULT=7"
  "ace_dvm;PASS;$ACE_DVMNEED;twin:ace_rtl_dma;+ACE_DVM=20 +ACE_EXCL=15"
  "bug_ace_dvm_fields;FAIL:VIOLATION ACE DVM-1;;twin:ace_rtl_dma;+ACE_DVM=20 +AMBA_FAULT=8"
  "bug_ace_dvm_twopart;FAIL:VIOLATION ACE DVM-2;;twin:ace_rtl_dma;+ACE_DVM=20 +AMBA_FAULT=9"
  "bug_ace_dvm_payload;FAIL:VIOLATION ACE DVM-3;;twin:ace_rtl_dma;+ACE_DVM=20 +AMBA_FAULT=10"
  "bug_ace_dvm_round;FAIL:VIOLATION ACE DVM-4;;twin:ace_rtl_dma;+ACE_DVM=20 +AMBA_FAULT=11"
  "bug_ace_dvm_complete;FAIL:VIOLATION ACE DVM-5;;twin:ace_rtl_dma;+ACE_DVM=4 +AMBA_FAULT=12"
  "ace_barrier;PASS;$ACE_BARNEED;twin:ace_model_lite;+ACE_BAR=25"
  "bug_ace_barrier_pair;FAIL:VIOLATION ACE BAR-2;;twin:ace_model_lite;+ACE_BAR=25 +ACE_BARFAULT=1"
  "bug_ace_barrier_id;FAIL:VIOLATION ACE BAR-3;;twin:ace_model_lite;+ACE_BAR=25 +ACE_BARFAULT=2"
  "chi_rni_rtl;PASS;$CHI_NEED;$CHI_RTL;"
  "chi_rni_rtl_2rnf;PASS;$CHI_NEED;$CHI_2;"
  "chi_xdata;PASS;$CHI_NEED;$CHI_X;"
  "chi_rnf_rtl;PASS;$CHI_NEED;$CHI_RNF;"
  "chi_rnf_rtl_2;PASS;$CHI_NEED;$CHI_RNF2;"
  "bug_chi_stale;FAIL:SCOREBOARD.*stale;;twin:chi_rni_rtl;+AMBA_FAULT=1"
  "bug_chi_illegal_state;FAIL:VIOLATION CHI ST-3;;twin:chi_rni_rtl;+AMBA_FAULT=2"
  "bug_chi_missing_snoop;FAIL:VIOLATION CHI ST-1;;twin:chi_rni_rtl;+AMBA_FAULT=3"
  "bug_chi_credit_leak;FAIL:VIOLATION CHI LNK-6;;twin:chi_rni_rtl;+AMBA_FAULT=4"
  "bug_chi_missing_compack;FAIL:VIOLATION CHI RSP-6;;twin:chi_rni_rtl;+AMBA_FAULT=5"
  "bug_chi_flitpend;FAIL:VIOLATION CHI LNK-8;;twin:chi_rni_rtl;+AMBA_FAULT=6"
  "bug_chi_rni_nocredit;FAIL:VIOLATION CHI LNK-1;;twin:chi_rni_rtl;+RNI_FAULT=1"
  "bug_chi_rni_x;FAIL:VIOLATION CHI X-1;;twin:chi_rni_rtl;+RNI_FAULT=2"
  "bug_chi_rnf_state;FAIL:VIOLATION CHI ST-3;;twin:chi_rnf_rtl;+RNF_FAULT=1"
  "bug_chi_rnf_snpdata;FAIL:VIOLATION CHI SNP-3;;twin:chi_rnf_rtl;+RNF_FAULT=2"
  "bug_chi_rnf_dataid;FAIL:VIOLATION CHI RSP-14;;twin:chi_rnf_rtl;+RNF_FAULT=3"
  "bug_chi_rnf_dupack;FAIL:VIOLATION CHI RSP-1;;twin:chi_rnf_rtl;+RNF_FAULT=4"
  "chi_dmt;PASS;$CHI_NEED_DMT;twin:chi_rni_rtl;+CHI_DMT=60"
  "chi_dmt_rtl_rnf;PASS;$CHI_NEED_DMT;twin:chi_rnf_rtl;+CHI_DMT=60"
  "bug_chi_dmt_retfields;FAIL:VIOLATION CHI DMT-1;;twin:chi_rni_rtl;+CHI_DMT=60 +AMBA_FAULT=7"
  "bug_chi_dmt_srcid;FAIL:VIOLATION CHI DMT-2;;twin:chi_rni_rtl;+CHI_DMT=60 +AMBA_FAULT=8"
  "bug_chi_dmt_ackto;FAIL:VIOLATION CHI DMT-3;;twin:chi_rni_rtl;+CHI_DMT=60 +AMBA_FAULT=9"
  "chi_dct;PASS;$CHI_NEED_DCT;twin:chi_rni_rtl;+CHI_DCT=60 +CHI_DMT=30"
  "chi_dct_rtl_rnf;PASS;$CHI_NEED_DCT;twin:chi_rnf_rtl;+CHI_DCT=60"
  "bug_chi_dct_fwdids;FAIL:VIOLATION CHI DCT-1;;twin:chi_rni_rtl;+CHI_DCT=60 +AMBA_FAULT=10"
  "bug_chi_dct_resp;FAIL:VIOLATION CHI DCT-3;;twin:chi_rni_rtl;+CHI_DCT=60 +AMBA_FAULT=11"
  "bug_chi_dct_homenid;FAIL:VIOLATION CHI DCT-2;;twin:chi_rni_rtl;+CHI_DCT=60 +AMBA_FAULT=12"
  "chi_dwt;PASS;$CHI_NEED_DWT;twin:chi_rni_rtl;+CHI_DWT=60 +CHI_DMT=30 +CHI_DCT=30"
  "bug_chi_dwt_resp;FAIL:VIOLATION CHI DWT-1;;twin:chi_rni_rtl;+CHI_DWT=60 +AMBA_FAULT=13"
  "bug_chi_dwt_target;FAIL:VIOLATION CHI DWT-2;;twin:chi_rni_rtl;+CHI_DWT=60 +RNI_FAULT=3"
  "chi_excl;PASS;$CHI_NEED_EXCL;twin:chi_rni_rtl;+CHI_EXCL=30 +CHI_DMT=40 +CHI_DCT=40"
  "bug_chi_excl_okay;FAIL:VIOLATION CHI EXC-1;;twin:chi_rni_rtl;+CHI_EXCL=30 +AMBA_FAULT=14"
  "bug_chi_excl_direct;FAIL:VIOLATION CHI EXC-2;;twin:chi_rni_rtl;+CHI_EXCL=30 +AMBA_FAULT=15"
  "bug_chi_excl_monitor;FAIL:SCOREBOARD.*exclusive monitor;;twin:chi_rni_rtl;+CHI_EXCL=30 +AMBA_FAULT=16"
  "chi_atomic;PASS;$CHI_NEED_ATM;twin:chi_rni_rtl;+CHI_ATOMIC=30 +CHI_EXCL=15 +CHI_DMT=40 +CHI_DCT=40 +CHI_DWT=40"
  "bug_chi_atm_align;FAIL:VIOLATION CHI ATM-1;;twin:chi_rni_rtl;+CHI_ATOMIC=30 +AMBA_FAULT=17"
  "bug_chi_atm_resp;FAIL:VIOLATION CHI ATM-2;;twin:chi_rni_rtl;+CHI_ATOMIC=30 +AMBA_FAULT=18"
  "bug_chi_atm_be;FAIL:VIOLATION CHI ATM-3;;twin:chi_rni_rtl;+CHI_ATOMIC=30 +AMBA_FAULT=19"
  "bug_chi_atm_wrong;FAIL:SCOREBOARD;;twin:chi_rni_rtl;+CHI_ATOMIC=30 +AMBA_FAULT=20"
  "bug_chi_atm_return;FAIL:SCOREBOARD.*atomic returned value;;twin:chi_rni_rtl;+CHI_ATOMIC=30 +AMBA_FAULT=21"
  "chi_dvm;PASS;$CHI_NEED_DVM;twin:chi_rni_rtl;+CHI_DVM=30 +CHI_ATOMIC=15 +CHI_EXCL=15 +CHI_DMT=40 +CHI_DCT=40 +CHI_DWT=40"
  "chi_dvm_rtl_rnf;PASS;$CHI_NEED_DVM;twin:chi_rnf_rtl;+CHI_DVM=30"
  "bug_chi_dvm_req;FAIL:VIOLATION CHI DVM-1;;twin:chi_rni_rtl;+CHI_DVM=40 +AMBA_FAULT=22"
  "bug_chi_dvm_payload;FAIL:VIOLATION CHI DVM-2;;twin:chi_rni_rtl;+CHI_DVM=40 +AMBA_FAULT=23"
  "bug_chi_dvm_oldpack;FAIL:VIOLATION CHI DVM-2;;twin:chi_rni_rtl;+CHI_DVM=40 +AMBA_FAULT=28"
  "bug_chi_dvm_resp;FAIL:VIOLATION CHI DVM-3;;twin:chi_rni_rtl;+CHI_DVM=40 +AMBA_FAULT=24"
  "bug_chi_dvm_sync;FAIL:VIOLATION CHI DVM-4;;twin:chi_rni_rtl;+CHI_DVM=40 +AMBA_FAULT=25"
  "bug_chi_dvm_comp;FAIL:VIOLATION CHI DVM-5;;twin:chi_rni_rtl;+CHI_DVM=40 +AMBA_FAULT=26"
  "chi_dct_rtl_fwd;PASS;$CHI_NEED_RDCT;$CHI_RNF_FWD;+CHI_DCT=60 +CHI_DMT=20"
  "chi_dvm_rtl_fwd;PASS;$CHI_NEED_RDVM;twin:chi_dct_rtl_fwd;+CHI_DVM=30 +CHI_DCT=40"
  "bug_chi_rnf_dct_homenid;FAIL:VIOLATION CHI DCT-2;;twin:chi_dct_rtl_fwd;+CHI_DCT=60 +RNF_FAULT=5"
  "bug_chi_rnf_dct_resp;FAIL:VIOLATION CHI DCT-3;;twin:chi_dct_rtl_fwd;+CHI_DCT=60 +RNF_FAULT=6"
  "bug_chi_rnf_dvm_early;FAIL:VIOLATION CHI DVM-3;;twin:chi_dct_rtl_fwd;+CHI_DVM=40 +RNF_FAULT=7"
)

rc=0
for c in "${CONFIGS[@]}"; do
  IFS=';' read -r name expect need opts runargs <<< "$c"
  pat=${expect#FAIL:}
  if [ $# -gt 0 ]; then case " $* " in *" $name "*) ;; *) continue ;; esac; fi
  out="$OUT_ROOT/$name"
  bin="$out/obj/Vtb"
  if [ "${opts#twin:}" != "$opts" ]; then
    bin="$OUT_ROOT/${opts#twin:}/obj/Vtb"
    if [ ! -x "$bin" ]; then echo "FAIL $name: the clean twin ${opts#twin:} has no binary (run it first)" | tee -a "$SUMMARY"; rc=1; continue; fi
  else
    # shellcheck disable=SC2086
    if ! "$HERE/tools/amba/build.sh" "$name" "$out" $opts > "$out.build.log" 2>&1; then
      echo "BUILD FAILED  $name (see $out.build.log)" | tee -a "$SUMMARY"; rc=1; continue
    fi
  fi
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 timeout "$RUN_TIMEOUT" "$bin" $runargs > "$out.run.log" 2>&1
  if [ "$expect" = PASS ]; then
    if grep -q "^AMBA E2E PASS" "$out.run.log" && ! grep -q "VIOLATION\|SCOREBOARD\|AMBA E2E FAIL\|STALLED" "$out.run.log" && grep -qE "${need:-.}" "$out.run.log"; then
      echo "ok   $name: PASS; $(grep -m1 'CLEAN cycles' "$out.run.log" | sed 's/^.*CLEAN //' | cut -c1-150)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: expected PASS with /${need:-.}/ (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  else
    if grep -q "^AMBA E2E FAIL" "$out.run.log" && ! grep -q "^AMBA E2E PASS" "$out.run.log" && grep -qE "$pat" "$out.run.log" && ! grep -q "timeout, no completion" "$out.run.log" && { [[ $name != bug_chi* ]] || ! grep -q STALLED "$out.run.log"; }; then
      echo "ok   $name: fault caught ($pat): $(grep -m1 -E "$pat" "$out.run.log" | cut -c1-170)" | tee -a "$SUMMARY"
    else
      echo "FAIL $name: the injected fault was NOT caught by '$pat' (see $out.run.log)" | tee -a "$SUMMARY"; rc=1
    fi
  fi
done
exit $rc
