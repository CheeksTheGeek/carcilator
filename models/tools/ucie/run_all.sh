#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every UCIe end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/ucie/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: RUN_FILTER (only the runs whose line contains this text), SUMMARY_FILE (default OUT_ROOT/summary.txt: concurrent invocations with different filters, SKIP_BUILD=1 and one OUT_ROOT need one each), OUT_ROOT (default /mnt/bulk/carc-scratch-models/ucie2/out), JOBS (parallel runs, default 6, never more), RUN_TIMEOUT (per run, default 900 s), SKIP_BUILD=1, CPUS.
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "UCIE E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "UCIE E2E FAIL" and the line "UCIE RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count and exits 1 when anything mismatched or when no run ran.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/ucie2/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
JOBS=${JOBS:-6}
[ "$JOBS" -le 6 ] || JOBS=6
CPUS=${CPUS:-1-15,17-31}
mkdir -p "$OUT_ROOT"
SUMMARY="${SUMMARY_FILE:-$OUT_ROOT/summary.txt}"
: > "$SUMMARY"

# name | build-time parameters. quick = the scaled timers (MS = 20000 ticks per millisecond, "defined here"); spec = the specification values (MS = 8,000,000)
CONFIGS=(
  "quick|-G MS=20000"
  "ctr|-G MS=20000 -G ADAPTER=0"
  "cont|-G MS=20000 -G CONT=1"
  "rev|-G MS=20000 -G BOARD_REV=1"
  "g4|-G MS=20000 -G MAXRATE=0"
  "spec|-G MS=8000000"
  "advrep|-G MS=20000 -G SELF=1 -G ADV=1 -G BAD=5"
  "adv|-G MS=20000 -G LANES=64 -G ADV=1"
  "advrev|-G MS=20000 -G SELF=1 -G ADV=1 -G BAD=7 -G BOARD_REV=1"
  "advr|-G MS=20000 -G LANES=64 -G ADV=1 -G BOARD_REV=1"
  "mgmt|-G MS=20000 -G SELF=1"
  "x8|-G MS=20000 -G LANES=8"
)

NEED_CTR="rust_blocks_rx>=100,sv_blocks_rx>=100,msgs>=200,frames>=1000,id_windows>=4,lfsr_windows>=6"
NEED_AD="rust_reg_ok>=13,sv_reg_ok>=63,rust_payload_rx>=200,sv_payload_rx>=200,flits>=400,msgs>=200,id_windows>=4,lfsr_windows>=6,rdi_changes>=1,fdi_changes>=1,shp_exits>=2,rust_shp_exits>=1"
NEED_RETRY="$NEED_AD,rust_crc_err>=1,sv_crc_err>=1,rust_replays>=1,sv_replays>=1"
NEED_F2="$NEED_AD,f2_flits>=300,pds_tokens>=4"
NEED_NR="rust_reg_ok>=13,sv_reg_ok>=63,rust_payload_rx>=200,sv_payload_rx>=200,flits>=400,msgs>=200,id_windows>=4,lfsr_windows>=6,rdi_changes>=1,fdi_changes>=1,nr_rust>=1,nr_sv>=1"
NEED_RLT="$NEED_AD,rlt_req_rust>=1,rlt_req_sv>=1"
# Advanced Package x64: the module under test is the SystemVerilog x64 module, 9.5.3.39 is read over the sideband (reg_extra), the repair counters are the Rust die's own
NEED_ADV="rust_reg_ok>=13,reg_extra>=1,rust_payload_rx>=200,sv_payload_rx>=200,flits>=400,msgs>=200,id_windows>=4,lfsr_windows>=6,rdi_changes>=1,fdi_changes>=1"
NEED_RAW="rust_reg_ok>=13,sv_reg_ok>=63,rust_payload_rx>=200,sv_payload_rx>=200,raw_words>=300,msgs>=200,id_windows>=4,lfsr_windows>=6,rdi_changes>=1,fdi_changes>=1"
NEED_SELF="self_a_payload_rx>=200,self_b_payload_rx>=200,repaired_lanes>=1,flits>=400,id_windows>=5,lfsr_windows>=6"
# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
RUNS=(
  "quick|PASS||$NEED_AD"
  "quick|PASS|+UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY"
  "ctr|PASS||$NEED_CTR"
  "cont|PASS||$NEED_AD"
  "rev|PASS||$NEED_AD"
  "g4|PASS||$NEED_AD"
  "spec|PASS|+UCIE_WATCH=90000000|$NEED_AD"
  "advrep|PASS||$NEED_SELF"
  "quick|PASS|+UCIE_SEED=1|$NEED_AD"
  "quick|PASS|+UCIE_SEED=2|$NEED_AD"
  "quick|PASS|+UCIE_SEED=3|$NEED_AD"
  "quick|PASS|+UCIE_SEED=4|$NEED_AD"
  "quick|PASS|+UCIE_SEED=5|$NEED_AD"
  "quick|PASS|+UCIE_SEED=6|$NEED_AD"
  "quick|PASS|+UCIE_SEED=7|$NEED_AD"
  "quick|PASS|+UCIE_SEED=8|$NEED_AD"
  "quick|PASS|+UCIE_SEED=9|$NEED_AD"
  "quick|PASS|+UCIE_SEED=10|$NEED_AD"
  "quick|PASS|+UCIE_SEED=11|$NEED_AD"
  "quick|PASS|+UCIE_SEED=12|$NEED_AD"
  "quick|PASS|+UCIE_SEED=13|$NEED_AD"
  "quick|PASS|+UCIE_SEED=14|$NEED_AD"
  "quick|PASS|+UCIE_SEED=15|$NEED_AD"
  "quick|PASS|+UCIE_SEED=16|$NEED_AD"
  "quick|PASS|+UCIE_SEED=17|$NEED_AD"
  "quick|PASS|+UCIE_SEED=18|$NEED_AD"
  "quick|PASS|+UCIE_SEED=19|$NEED_AD"
  "quick|PASS|+UCIE_SEED=20|$NEED_AD"
  "advrev|PASS||$NEED_SELF"
  "quick|FAIL:UC-SB5|+FAULT=1"
  "quick|FAIL:UC-SB6|+FAULT=2"
  "quick|FAIL:UC-SB8|+FAULT=3"
  "quick|FAIL:UC-SB9|+FAULT=4"
  "quick|FAIL:UC-SB10|+FAULT=5"
  "quick|FAIL:UC-SB2|+FAULT=6"
  "quick|FAIL:UC-SB1|+FAULT=7"
  "quick|FAIL:UC-SB3|+FAULT=8"
  "quick|FAIL:UC-SB4|+FAULT=9"
  "quick|FAIL:UC-LT6|+FAULT=10"
  "quick|FAIL:UC-LT9|+FAULT=11"
  "quick|FAIL:UC-LT3|+FAULT=12"
  "quick|FAIL:UC-PN1|+FAULT=20"
  "quick|FAIL:UC-PN3|+FAULT=21"
  "quick|FAIL:UC-PN4|+FAULT=22"
  "quick|FAIL:UC-PN2|+FAULT=23"
  "quick|FAIL:UC-MB1|+FAULT=30"
  "quick|FAIL:UC-MB4|+FAULT=31"
  "quick|FAIL:UC-MB2|+FAULT=32"
  "quick|FAIL:UC-MB3|+FAULT=33"
  "ctr|FAIL:UC-MB6|+FAULT=34"
  "quick|FAIL:UC-MB7|+FAULT=35"
  "quick|FAIL:UC-TR1|+FAULT=40"
  "quick|FAIL:UC-TR2|+FAULT=41"
  "quick|FAIL:UC-TR3|+FAULT=42"
  "quick|FAIL:UC-TR4|+FAULT=43"
  "quick|FAIL:UC-AD1|+FAULT=50"
  "quick|FAIL:UC-AD2|+FAULT=51"
  "quick|FAIL:UC-AD3|+FAULT=52"
  "quick|FAIL:UC-AD4|+FAULT=53"
  "quick|FAIL:UC-AD6|+FAULT=54"
  "quick|FAIL:UC-AD7|+FAULT=55"
  "quick|FAIL:UC-PR1|+FAULT=56"
  "quick|FAIL:UC-PR2|+FAULT=57"
  "quick|FAIL:UC-MT2|+FAULT=58"
  "quick|FAIL:UC-AD5|+FAULT=59 +UCIE_FLIPSV=3000"
  "quick|FAIL:UC-SB11|+FAULT=70"
  "quick|FAIL:UC-SB12|+FAULT=71"
  "quick|FAIL:UC-SB14|+FAULT=72"
  "quick|FAIL:UC-SB12|+FAULT=73"
  "quick|FAIL:UC-SB15|+FAULT=74"
  "quick|FAIL:UC-RD2|+FAULT=60"
  "quick|FAIL:UC-RD3|+FAULT=61"
  "quick|FAIL:UC-RD4|+FAULT=62"
  "quick|FAIL:UC-FD2|+FAULT=63"
  "quick|FAIL:UC-FD3|+FAULT=64"
  "quick|FAIL:UC-FD1|+FAULT=65"
  "quick|PASS|+UCIE_FORMAT=2|$NEED_F2"
  "quick|PASS|+UCIE_FORMAT=2 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY,f2_flits>=300,pds_tokens>=4"
  "quick|PASS|+UCIE_FORMAT=1|$NEED_RAW"
  "quick|FAIL:UC-AD8|+UCIE_FORMAT=2 +FAULT=80"
  "quick|FAIL:UC-AD9|+UCIE_FORMAT=2 +FAULT=81"
  "quick|FAIL:UC-AD10|+UCIE_FORMAT=2 +FAULT=82"
  "quick|FAIL:UC-AD11|+UCIE_FORMAT=2 +FAULT=83"
  "quick|FAIL:UC-AD12|+UCIE_FORMAT=2 +FAULT=84"
  "quick|FAIL:UC-AD13|+UCIE_FORMAT=2 +FAULT=85"
  "quick|FAIL:UC-AD14|+UCIE_FORMAT=2 +FAULT=86 +UCIE_FLIPSV=3000"
  "quick|FAIL:UC-AD15|+UCIE_FORMAT=2 +FAULT=87"
  "quick|FAIL:UC-AD16|+UCIE_FORMAT=1 +FAULT=88"
  "quick|FAIL:UC-RG2|+FAULT=110"
  "quick|FAIL:UC-RG3|+FAULT=111"
  "quick|FAIL:UC-RG1|+FAULT=112"
  "quick|FAIL:UC-RG4|+FAULT=113"
  "quick|PASS|+UCIE_PM=3|$NEED_AD,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|PASS|+UCIE_PM=3 +UCIE_FORMAT=2|$NEED_F2,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|PASS|+UCIE_PM=3 +UCIE_FORMAT=1|$NEED_RAW,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|FAIL:UC-PM1|+UCIE_PM=1 +FAULT=100"
  "quick|FAIL:UC-PM2|+UCIE_PM=1 +FAULT=101"
  "quick|FAIL:UC-PM3|+UCIE_PM=1 +FAULT=102"
  "quick|FAIL:UC-PM4|+UCIE_PM=1 +FAULT=103"
  "quick|FAIL:UC-PM7|+UCIE_PM=1 +FAULT=193"
  "quick|FAIL:UC-RD7|+UCIE_PM=1 +FAULT=195"
  "quick|FAIL:UC-RD6|+UCIE_PM=1 +FAULT=196"
  "quick|FAIL:UC-PM6|+UCIE_PM=1 +FAULT=197"
  "quick|FAIL:UC-FD5|+UCIE_PM=1 +FAULT=198"
  "quick|FAIL:UC-FD4|+UCIE_PM=1 +FAULT=199"
  "quick|FAIL:UC-SH1|+FAULT=120"
  "quick|FAIL:UC-SH2|+FAULT=121"
  "quick|FAIL:UC-SH3|+FAULT=122"
  "quick|FAIL:UC-SH1|+FAULT=123"
  "quick|FAIL:UC-SH1|+UCIE_PM=1 +FAULT=124"
  "quick|PASS|+UCIE_FORMAT=2 +UCIE_PM=1|$NEED_F2,pm_l1_in>=1,rdi_stalls>=2,fdi_stalls>=2,pm_ad_rsp>=1,pm_ad_exit>=2"
  "quick|PASS|+UCIE_FORMAT=4|$NEED_AD"
  "quick|PASS|+UCIE_FORMAT=4 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY"
  "quick|PASS|+UCIE_FORMAT=4 +UCIE_PM=3|$NEED_AD,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|PASS|+UCIE_FORMAT=5|$NEED_AD"
  "quick|PASS|+UCIE_FORMAT=5 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY"
  "quick|PASS|+UCIE_FORMAT=5 +UCIE_PM=3|$NEED_AD,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|PASS|+UCIE_FORMAT=6|$NEED_AD"
  "quick|PASS|+UCIE_FORMAT=6 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY"
  "quick|PASS|+UCIE_FORMAT=6 +UCIE_PM=3|$NEED_AD,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|PASS|+UCIE_ADV_SV=B0000B0 +UCIE_ADV_RUST=30000B0|$NEED_AD"
  "quick|PASS|+UCIE_MUX=1 +UCIE_FORMAT=3|$NEED_AD,rust_stk1_rx>=100"
  "quick|PASS|+UCIE_MUX=1 +UCIE_FORMAT=2|$NEED_AD,rust_stk1_rx>=100"
  "quick|PASS|+UCIE_MUX=1 +UCIE_FORMAT=4|$NEED_AD,rust_stk1_rx>=100"
  "quick|PASS|+UCIE_MUX=1 +UCIE_FORMAT=5|$NEED_AD,rust_stk1_rx>=100"
  "quick|PASS|+UCIE_MUX=1 +UCIE_FORMAT=6|$NEED_AD,rust_stk1_rx>=100"
  "quick|PASS|+UCIE_MUX=1 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY,rust_stk1_rx>=100"
  "quick|PASS|+UCIE_MUX=1 +UCIE_FORMAT=2 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY,rust_stk1_rx>=100"
  "quick|PASS|+UCIE_MUX=1 +UCIE_PM=3|$NEED_AD,rust_stk1_rx>=100,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|FAIL:UC-ST1|+UCIE_MUX=1 +FAULT=130"
  "quick|FAIL:UC-ST3|+UCIE_MUX=1 +FAULT=131"
  "quick|FAIL:UC-ST2|+FAULT=132"
  "quick|PASS|+UCIE_CXL=1|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=2|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=3|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=4|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=1 +UCIE_ROLE=up|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=2 +UCIE_ROLE=up|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=4 +UCIE_ROLE=up|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=1 +UCIE_CXLTYPE=3|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=1 +UCIE_MUX=1|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=1 +UCIE_CXLTYPE=0|$NEED_AD,rust_io_rx>=100"
  "quick|PASS|+UCIE_CXL=1 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=2 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=4 +UCIE_FLIPSV=3000 +UCIE_FLIPRUST=5000|$NEED_RETRY,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50"
  "quick|PASS|+UCIE_CXL=1 +UCIE_PM=3|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|PASS|+UCIE_CXL=2 +UCIE_PM=1|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50,pm_l1_in>=1,pm_l1_out>=1,rdi_stalls>=2,fdi_stalls>=2,pm_ad_rsp>=1,pm_ad_exit>=2"
  "quick|PASS|+UCIE_CXL=2 +UCIE_PM=3|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50,pm_l1_in>=2,pm_l1_out>=2,pm_l2_in>=2,pm_l2_out>=2,rdi_stalls>=4,fdi_stalls>=4,pm_ad_rsp>=2,pm_ad_exit>=2"
  "quick|PASS|+UCIE_CXL=2 +UCIE_PM=2|$NEED_AD,rust_io_rx>=50,rust_cm_rx>=50,rust_arb_rx>=50,pm_l2_in>=1,pm_l2_out>=1,rdi_stalls>=2,fdi_stalls>=2,pm_ad_rsp>=1"
  "quick|PASS|+UCIE_SHPMUTE=1|$NEED_AD,retrains>=2,shp_exits>=2"
  "quick|PASS|+UCIE_SHPMUTE=2|$NEED_AD,retrains>=2,shp_exits>=2"
  "quick|FAIL:UC-LT10|+UCIE_SHPMUTE=1 +FAULT=150"
  "quick|FAIL:UC-LT2|+UCIE_SHPMUTE=1 +FAULT=151"
  "quick|FAIL:UC-SB13|+FAULT=152"
  "quick|FAIL:UC-LT1|+UCIE_SHPMUTE=1 +FAULT=153"
  "quick|PASS|+UCIE_MGMT=2|$NEED_AD,mg_sv_mb_rx>=24,mg_rust_mb_rx>=24"
  "quick|PASS|+UCIE_MGMT=2 +UCIE_FORMAT=4|$NEED_AD,mg_sv_mb_rx>=24,mg_rust_mb_rx>=24"
  "quick|PASS|+UCIE_MGMT=3 +UCIE_FORMAT=5|$NEED_AD,mg_sv_mb_rx>=36,mg_rust_mb_rx>=36"
  "quick|PASS|+UCIE_MGMT=1 +UCIE_FORMAT=6|$NEED_AD,mg_sv_mb_rx>=12,mg_rust_mb_rx>=12"
  "quick|PASS|+UCIE_SBFE=1 +UCIE_SBMGMT=2|$NEED_AD,sbfe_up>=1,mg_sv_sb_rx>=24,mg_rust_sb_rx>=24"
  "quick|PASS|+UCIE_MGMT=2 +UCIE_SBFE=1 +UCIE_SBMGMT=3|$NEED_AD,sbfe_up>=1,mg_sv_sb_rx>=36,mg_rust_sb_rx>=36,mg_sv_mb_rx>=24,mg_rust_mb_rx>=24"
  "quick|PASS|+UCIE_SBFE=1|$NEED_AD,sbfe_up>=1"
  "quick|PASS|+UCIE_SBFE=1 +UCIE_NOMTP +UCIE_SBMGMT=2|$NEED_AD"
  "quick|PASS|+UCIE_SBFE=1 +UCIE_NOSFES +UCIE_SBMGMT=2|$NEED_AD"
  "quick|FAIL:UC-MG2|+UCIE_MGMT=2 +FAULT=160"
  "quick|FAIL:UC-MG2|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +FAULT=160"
  "quick|FAIL:UC-MG3|+UCIE_MGMT=2 +FAULT=161"
  "quick|FAIL:UC-MG3|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +FAULT=161"
  "quick|FAIL:UC-MG4|+UCIE_MGMT=2 +FAULT=162"
  "quick|FAIL:UC-MG4|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +FAULT=162"
  "quick|FAIL:UC-MG1|+UCIE_MGMT=2 +FAULT=163"
  "quick|FAIL:UC-MG1|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +FAULT=163"
  "quick|FAIL:UC-MG3|+UCIE_MGMT=2 +FAULT=164"
  "quick|FAIL:UC-MG3|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +FAULT=164"
  "quick|FAIL:UC-MT4|+UCIE_SBFE=1 +UCIE_NOMTP +FAULT=165"
  "quick|FAIL:UC-MT3|+UCIE_SBFE=1 +UCIE_NOSFES +FAULT=166"
  "quick|PASS|+UCIE_LATESV=3|$NEED_AD,repairs>=2,degrades>=1,trainerrors<=0"
  "quick|PASS|+UCIE_LATERUST=12|$NEED_AD,repairs>=2,degrades>=1,trainerrors<=0"
  "quick|PASS|+UCIE_LATESV=3 +UCIE_FORMAT=2|$NEED_F2,repairs>=2,degrades>=1,trainerrors<=0"
  "quick|PASS|+UCIE_LATERUST=12 +UCIE_CXL=1|$NEED_AD,rust_io_rx>=50,repairs>=2,degrades>=1,trainerrors<=0"
  "x8|PASS||$NEED_AD"
  "x8|PASS|+UCIE_STUCKSV=1|$NEED_AD,degrades>=2"
  "x8|PASS|+UCIE_STUCKRUST=6|$NEED_AD,degrades>=2"
  "x8|PASS|+UCIE_STUCKSV=1 +UCIE_STUCKRUST=6|$NEED_AD,degrades>=2"
  "x8|PASS|+UCIE_LATESV=2|$NEED_AD,repairs>=2,degrades>=1,trainerrors<=0"
  "x8|PASS|+UCIE_LATERUST=5|$NEED_AD,repairs>=2,degrades>=1,trainerrors<=0"
  "x8|PASS|+UCIE_MGMT=2|$NEED_AD,mg_sv_mb_rx>=24"
  "x8|FAIL:UC-LN3|+UCIE_STUCKSV=1 +FAULT=140"
  "quick|PASS|+UCIE_COMP=1|$NEED_AD,comp_ok>=4,trainerrors<=0"
  "quick|PASS|+UCIE_COMP=2|$NEED_AD,comp_ok>=5,trainerrors<=0"
  "quick|PASS|+UCIE_COMP=3|$NEED_AD,comp_ok>=3,rust_crc_err>=0,trainerrors<=0"
  "quick|PASS|+UCIE_COMP=4|$NEED_AD,comp_ok>=2,trainerrors<=0"
  "quick|PASS|+UCIE_COMP=5|$NEED_AD,comp_ok>=3,trainerrors>=1"
  "quick|PASS|+UCIE_COMP=6|$NEED_AD,comp_ok>=3,trainerrors>=1"
  "quick|PASS|+UCIE_COMP=7|$NEED_AD,comp_ok>=3,trainerrors>=1"
  "quick|PASS|+UCIE_COMP=5 +UCIE_FORMAT=2|$NEED_F2,comp_ok>=3,trainerrors>=1"
  "quick|PASS|+UCIE_COMP=6 +UCIE_FORMAT=6|$NEED_AD,comp_ok>=3,trainerrors>=1"
  "quick|PASS|+UCIE_COMP=7 +UCIE_FORMAT=4|$NEED_AD,comp_ok>=3,trainerrors>=1"
  "quick|FAIL:UC-CP6|+UCIE_COMP=5 +FAULT=180"
  "quick|FAIL:UC-CP6|+UCIE_COMP=6 +FAULT=180"
  "quick|FAIL:UC-CP2|+UCIE_COMP=6 +FAULT=181"
  "quick|FAIL:UC-RG1|+UCIE_COMP=5 +FAULT=182"
  "quick|FAIL:UC-RG1|+UCIE_COMP=6 +FAULT=183"
  "quick|PASS|+UCIE_LD=1|$NEED_AD,trainerrors>=1,rdi_changes>=1"
  "quick|PASS|+UCIE_LD=2|$NEED_AD,trainerrors>=1"
  "quick|PASS|+UCIE_LD=3|$NEED_AD,trainerrors>=1"
  "quick|PASS|+UCIE_LD=4|$NEED_AD,trainerrors>=1"
  "quick|PASS|+UCIE_LD=1 +UCIE_FORMAT=6|$NEED_AD,trainerrors>=1"
  "quick|PASS|+UCIE_LD=4 +UCIE_FORMAT=2|$NEED_F2,trainerrors>=1"
  "quick|FAIL:UC-LD1|+UCIE_LD=3 +FAULT=190"
  "quick|FAIL:UC-LD2|+UCIE_LD=1 +FAULT=191"
  "quick|FAIL:UC-LD2|+UCIE_LD=4 +FAULT=191"
  "quick|FAIL:UC-SB13|+UCIE_LD=1 +FAULT=192"
  "quick|PASS|+UCIE_LD=5|$NEED_AD,trainerrors>=1"
  "quick|PASS|+UCIE_LD=6|$NEED_AD,trainerrors>=1"
  "quick|FAIL:UC-SB16|+UCIE_LD=5 +FAULT=194"
  "quick|FAIL:UC-SB16|+UCIE_LD=6 +FAULT=194"
  "quick|FAIL:UC-CP1|+UCIE_COMP=1 +FAULT=170"
  "quick|FAIL:UC-CP2|+UCIE_COMP=1 +FAULT=171"
  "quick|FAIL:UC-CP3|+UCIE_COMP=2 +FAULT=172"
  "quick|FAIL:UC-CP4|+UCIE_COMP=2 +FAULT=173"
  "quick|FAIL:UC-CP4|+UCIE_COMP=2 +FAULT=174"
  "quick|FAIL:UC-CP5|+UCIE_COMP=4 +FAULT=175"
  "quick|PASS|+UCIE_RECAL=1|$NEED_AD,recals>=2"
  "quick|PASS|+UCIE_RECAL=2|$NEED_AD,recals>=2"
  "quick|PASS|+UCIE_RECAL=3|$NEED_AD,recals>=4"
  "quick|PASS|+UCIE_RECAL=3 +UCIE_FORMAT=2|$NEED_F2,recals>=4"
  "cont|PASS|+UCIE_RECAL=3|$NEED_AD,recals>=4"
  "quick|FAIL:UC-RC1|+UCIE_RECAL=1 +FAULT=200"
  "quick|FAIL:UC-RC2|+UCIE_RECAL=1 +FAULT=201"
  "quick|PASS|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +UCIE_HB=14|$NEED_AD,sbfe_up>=1,mg_sv_sb_rx>=24,mg_rust_sb_rx>=24,mg_hb>=6"
  "quick|PASS|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +UCIE_SBMGPAR=1 +UCIE_HB=40|$NEED_AD"
  "quick|PASS|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +UCIE_SBFAULT=noidone +UCIE_HB=22|$NEED_AD"
  "quick|FAIL:UC-MG5|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +UCIE_HB=14 +FAULT=202"
  "quick|FAIL:UC-MG6|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +UCIE_SBMGPAR=1 +UCIE_HB=14 +FAULT=203"
  "quick|FAIL:UC-MG7|+UCIE_SBFE=1 +UCIE_SBMGMT=2 +UCIE_SBFAULT=noidone +UCIE_HB=24 +FAULT=204"
  "quick|PASS|+UCIE_ADV_SV=1F8000B0 +UCIE_ADV_RUST=1F8000B0 +UCIE_LC_SV=0000a000 +UCIE_LC_RUST=0000c000|$NEED_AD"
  "quick|PASS|+UCIE_ADV_SV=1F8000B0 +UCIE_ADV_RUST=1F8000B0 +UCIE_LC_SV=0001e000|$NEED_AD"
  "quick|FAIL:UC-RG6|+UCIE_ADV_SV=1F8000B0 +UCIE_ADV_RUST=1F8000B0 +UCIE_LC_SV=0000a000 +UCIE_LC_RUST=0000c000 +FAULT=205"
  "quick|FAIL:UC-RG5|+FAULT=206"
  "quick|PASS|+UCIE_SELFMBX=1|$NEED_AD,sv_mbx_ok>=5"
  "quick|PASS|+UCIE_SELFMBX=1 +UCIE_CXL=1|$NEED_AD,rust_io_rx>=50,sv_mbx_ok>=5"
  "quick|FAIL:UC-CX3|+UCIE_CXL=1 +FAULT=133"
  "quick|FAIL:UC-CX4|+UCIE_CXL=1 +FAULT=134"
  "quick|FAIL:UC-CX2|+UCIE_CXL=1 +FAULT=135"
  "quick|FAIL:UC-CX1|+UCIE_CXL=1 +UCIE_ROLE=up +FAULT=136"
  "quick|FAIL:UC-CX3|+UCIE_CXL=1 +FAULT=137"
  "quick|PASS|+UCIE_STUCKSV=3|$NEED_AD,degrades>=1"
  "quick|PASS|+UCIE_STUCKSV=11|$NEED_AD,degrades>=1"
  "quick|PASS|+UCIE_STUCKRUST=5|$NEED_AD,degrades>=1"
  "quick|PASS|+UCIE_STUCKRUST=12|$NEED_AD,degrades>=1"
  "quick|PASS|+UCIE_STUCKSV=2 +UCIE_STUCKRUST=13|$NEED_AD,degrades>=1"
  "quick|PASS|+UCIE_STUCKSV=6 +UCIE_FORMAT=2|$NEED_AD,degrades>=1"
  "quick|PASS|+UCIE_STUCKRUST=9 +UCIE_FORMAT=6|$NEED_AD,degrades>=1"
  "quick|PASS|+UCIE_STUCKSV=14 +UCIE_CXL=1|$NEED_AD,degrades>=1"
  "quick|PASS|+UCIE_STUCKRUST=1 +UCIE_MUX=1|$NEED_AD,degrades>=1"
  "quick|FAIL:UC-LN3|+UCIE_STUCKSV=3 +FAULT=140"
  "quick|FAIL:UC-LN3|+UCIE_STUCKSV=12 +FAULT=140"
  "quick|FAIL:UC-LN3|+UCIE_LATESV=3 +FAULT=140"
  "quick|FAIL:UC-LN3|+UCIE_LATERUST=12 +FAULT=140"
  "x8|FAIL:UC-LN3|+UCIE_LATESV=2 +FAULT=140"
  "quick|PASS|+UCIE_MBX=1|$NEED_AD,mbx_ok>=5"
  "quick|PASS|+UCIE_MBX=1 +UCIE_FORMAT=2|$NEED_AD,mbx_ok>=5"
  "quick|PASS|+UCIE_MBX=1 +UCIE_FORMAT=6|$NEED_AD,mbx_ok>=5"
  "quick|FAIL:UC-RG1|+UCIE_MBX=1 +FAULT=141"
  "quick|FAIL:UC-MX1|+UCIE_MBX=1 +FAULT=142"
  "mgmt|PASS|+UCIE_MGMT=2|self_a_payload_rx>=100,self_b_payload_rx>=100,flits>=200,mg_mtp_rx>=40,mg_flits>=20"
  "mgmt|PASS|+UCIE_MGMT=2 +UCIE_FORMAT=4|self_a_payload_rx>=100,self_b_payload_rx>=100,flits>=200,mg_mtp_rx>=40"
  "mgmt|PASS|+UCIE_MGMT=2 +UCIE_FORMAT=5|self_a_payload_rx>=100,self_b_payload_rx>=100,flits>=200,mg_mtp_rx>=40"
  "mgmt|PASS|+UCIE_MGMT=2 +UCIE_FORMAT=6|self_a_payload_rx>=100,self_b_payload_rx>=100,flits>=200,mg_mtp_rx>=40"
  "mgmt|PASS|+UCIE_MGMT=1|self_a_payload_rx>=100,self_b_payload_rx>=100,flits>=200,mg_mtp_rx>=20"
  "mgmt|PASS|+UCIE_MGMT=3|self_a_payload_rx>=100,self_b_payload_rx>=100,flits>=200,mg_mtp_rx>=60"
  "mgmt|PASS|+UCIE_SBMGMT=2|self_a_payload_rx>=100,self_b_payload_rx>=100,flits>=200,mg_sb_mtp_rx>=40,mg_sb_msgs>=50"
  "mgmt|PASS|+UCIE_MGMT=2 +UCIE_SBMGMT=2|self_a_payload_rx>=100,self_b_payload_rx>=100,flits>=200,mg_mtp_rx>=40,mg_sb_mtp_rx>=40"
  "mgmt|FAIL:UC-MG2|+UCIE_MGMT=2 +UCIE_MGFAULT=init"
  "mgmt|FAIL:UC-MG3|+UCIE_MGMT=2 +UCIE_MGFAULT=overdraw"
  "mgmt|FAIL:UC-MG4|+UCIE_MGMT=2 +UCIE_MGFAULT=badvc"
  "mgmt|FAIL:UC-MG1|+UCIE_MGMT=2 +UCIE_MGFAULT=reserved"
  "mgmt|FAIL:UC-MG3|+UCIE_MGMT=2 +UCIE_MGFAULT=infinite"
  "mgmt|FAIL:UC-MG1|+UCIE_SBMGMT=2 +UCIE_SBFAULT=reserved"
  "mgmt|FAIL:UC-MG2|+UCIE_SBMGMT=2 +UCIE_SBFAULT=init"
  "mgmt|FAIL:UC-MG3|+UCIE_SBMGMT=2 +UCIE_SBFAULT=overdraw"
  "mgmt|FAIL:UC-MG4|+UCIE_SBMGMT=2 +UCIE_SBFAULT=badvc"
  "mgmt|FAIL:UC-MT1|+UCIE_SBMGMT=2 +UCIE_SBUNDECL"
  "quick|PASS|+UCIE_ADV_SV=50000B0 +UCIE_ADV_RUST=18000B0|$NEED_AD"
  "quick|FAIL:UC-AD1|+UCIE_FORMAT=4 +FAULT=50"
  "quick|FAIL:UC-AD1|+UCIE_FORMAT=5 +FAULT=50"
  "quick|FAIL:UC-AD1|+UCIE_FORMAT=6 +FAULT=50"
  "quick|FAIL:UC-AD2|+UCIE_FORMAT=4 +FAULT=51"
  "quick|FAIL:UC-AD2|+UCIE_FORMAT=5 +FAULT=51"
  "quick|FAIL:UC-AD1|+UCIE_FORMAT=5 +FAULT=125"
  "quick|FAIL:UC-AD1|+UCIE_FORMAT=6 +FAULT=125"
  "quick|FAIL:UC-AD3|+UCIE_FORMAT=6 +FAULT=52"
  "quick|FAIL:UC-AD6|+UCIE_FORMAT=4 +FAULT=54"
  "quick|PASS|+UCIE_ADV_SV=1000090|$NEED_NR"
  "quick|PASS|+UCIE_ADV_RUST=1000090|$NEED_NR"
  "quick|PASS|+UCIE_ADV_SV=1000090 +UCIE_ADV_RUST=1000090 +UCIE_LD=7|$NEED_NR,trainerrors>=1,sv_crc_err>=1"
  "quick|PASS|+UCIE_FORMAT=2 +UCIE_ADV_SV=800090|$NEED_NR,f2_flits>=300,pds_tokens>=4"
  "quick|PASS|+UCIE_FORMAT=2 +UCIE_ADV_SV=800090 +UCIE_LD=7|$NEED_NR,f2_flits>=600,pds_tokens>=4,trainerrors>=1,sv_crc_err>=1"
  "quick|PASS|+UCIE_FORMAT=4 +UCIE_ADV_SV=2000090|$NEED_NR"
  "quick|PASS|+UCIE_FORMAT=4 +UCIE_ADV_SV=2000090 +UCIE_LD=7|$NEED_NR,trainerrors>=1,sv_crc_err>=1"
  "quick|PASS|+UCIE_FORMAT=5 +UCIE_ADV_SV=4000090|$NEED_NR"
  "quick|PASS|+UCIE_FORMAT=5 +UCIE_ADV_SV=4000090 +UCIE_LD=7|$NEED_NR,trainerrors>=1,sv_crc_err>=1"
  "quick|PASS|+UCIE_FORMAT=6 +UCIE_ADV_SV=8000090|$NEED_NR"
  "quick|PASS|+UCIE_FORMAT=6 +UCIE_ADV_SV=8000090 +UCIE_ADV_RUST=8000090 +UCIE_LD=7|$NEED_NR,trainerrors>=1,sv_crc_err>=1"
  "quick|FAIL:UC-AD17|+UCIE_ADV_SV=1000090 +FAULT=209"
  "quick|FAIL:UC-AD17|+UCIE_FORMAT=2 +UCIE_ADV_SV=800090 +FAULT=209"
  "quick|FAIL:UC-AD18|+UCIE_ADV_SV=1000090 +UCIE_ADV_RUST=1000090 +UCIE_LD=7 +FAULT=208"
  "quick|FAIL:UC-AD18|+UCIE_FORMAT=2 +UCIE_ADV_SV=800090 +UCIE_LD=7 +FAULT=208"
  "quick|PASS|+UCIE_ADV_SV=20000B0 +UCIE_NOFMT=1|inv_pe_rust>=1,inv_pe_sv>=1,nofmt_down>=1,ato_rust>=1,ato_sv>=1,msgs>=100"
  "quick|PASS|+UCIE_LC_SV=8000 +UCIE_NOFMT=1|inv_pe_rust>=1,inv_pe_sv>=1,nofmt_down>=1,msgs>=100"
  "quick|PASS|+UCIE_LC_RUST=8000 +UCIE_NOFMT=1|inv_pe_rust>=1,inv_pe_sv>=1,nofmt_down>=1,msgs>=100"
  "quick|PASS|+UCIE_FORMAT=2 +UCIE_ADV_SV=20000B0 +UCIE_NOFMT=1|inv_pe_rust>=1,inv_pe_sv>=1,nofmt_down>=1,msgs>=100"
  "quick|FAIL:UC-AD19|+UCIE_ADV_SV=20000B0 +UCIE_NOFMT=2 +FAULT=207"
  "quick|FAIL:UC-AD19|+UCIE_LC_SV=8000 +UCIE_NOFMT=2 +FAULT=207"
  "quick|PASS|+UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=700|$NEED_RLT,rlt_ins_rust>=2,rlt_chk_sv>=2,rlt_ins_sv>=2,rlt_chk_rust>=2,rlt_err_sv<=0,rlt_err_rust<=0"
  "quick|PASS|+UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=700 +UCIE_RLT_BAD=1|$NEED_RLT,rlt_ins_rust>=2,rlt_chk_sv>=2,rlt_ins_sv>=2,rlt_chk_rust>=2,rlt_err_sv>=1"
  "quick|PASS|+UCIE_RLT_RUST=10 +UCIE_RLT_SV=20 +UCIE_RLT=700|$NEED_AD,rlt_req_rust>=1,rlt_req_sv<=0,rlt_ins_rust>=2,rlt_chk_sv>=2,rlt_ins_sv<=0,rlt_chk_rust<=0"
  "quick|PASS|+UCIE_RLT_RUST=20 +UCIE_RLT_SV=10 +UCIE_RLT=700|$NEED_AD,rlt_req_sv>=1,rlt_req_rust<=0,rlt_ins_sv>=2,rlt_chk_rust>=2,rlt_ins_rust<=0,rlt_chk_sv<=0"
  "quick|PASS|+UCIE_RLT_RUST=10 +UCIE_RLT_SV=00 +UCIE_RLT=300|rust_reg_ok>=13,sv_reg_ok>=63,rust_payload_rx>=200,sv_payload_rx>=200,rlt_req_rust>=1,rlt_nak_rust>=1,rlt_ins_rust<=0"
  "quick|PASS|+UCIE_RLT_RUST=00 +UCIE_RLT_SV=10 +UCIE_RLT=300|rust_reg_ok>=13,sv_reg_ok>=63,rust_payload_rx>=200,sv_payload_rx>=200,rlt_req_sv>=1,rlt_nak_sv>=1,rlt_ins_sv<=0"
  "quick|PASS|+UCIE_RLT_RUST=B0 +UCIE_RLT_SV=B0 +UCIE_RLT=1200|$NEED_RLT,rlt_ins_rust>=1,rlt_chk_sv>=1,rlt_ins_sv>=1,rlt_chk_rust>=1"
  "quick|PASS|+UCIE_FORMAT=2 +UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=1400|$NEED_RLT,f2_flits>=300,rlt_ins_rust>=2,rlt_chk_sv>=2,rlt_ins_sv>=2,rlt_chk_rust>=2"
  "quick|PASS|+UCIE_FORMAT=5 +UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=700|$NEED_RLT,rlt_ins_rust>=2,rlt_chk_sv>=2,rlt_ins_sv>=2,rlt_chk_rust>=2"
  "quick|PASS|+UCIE_ADV_SV=1000090 +UCIE_ADV_RUST=1000090 +UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=700|rust_reg_ok>=13,sv_reg_ok>=63,nr_rust>=1,nr_sv>=1,rlt_ins_rust>=2,rlt_chk_sv>=2,rlt_ins_sv>=2,rlt_chk_rust>=2"
  "quick|PASS|+UCIE_PM=1 +UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=700|$NEED_RLT,pm_l1_in>=1,rlt_ins_rust>=2,rlt_chk_sv>=2,rlt_ins_sv>=2,rlt_chk_rust>=2"
  "quick|PASS|+UCIE_RLT_RUST=30 +UCIE_RLT_SV=10 +UCIE_RLT=300 +UCIE_RLTMUTE=1|rlt_req_sv>=1,ato_sv>=1,trainerrors>=1"
  "quick|FAIL:UC-RL1|+UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=700 +FAULT=210"
  "quick|FAIL:UC-RL2|+UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=700 +FAULT=211"
  "quick|FAIL:UC-RL3|+UCIE_RLT_RUST=30 +UCIE_RLT_SV=30 +UCIE_RLT=700 +UCIE_RLT_BAD=1 +FAULT=212"
  "quick|FAIL:UC-RL3|+UCIE_RLT_RUST=00 +UCIE_RLT_SV=10 +UCIE_RLT=300 +FAULT=213"
  "adv|PASS||$NEED_ADV,ckrep_tx<=0,ckrep_rx<=0,valrep_tx<=0,valrep_rx<=0"
  "adv|PASS|+UCIE_PINDEF_SV=ckp:lo|$NEED_ADV,ckrep_rx>=1,ckrep_tx<=0,valrep_rx<=0"
  "adv|PASS|+UCIE_PINDEF_SV=ckn:hi|$NEED_ADV,ckrep_rx>=1,ckrep_tx<=0,valrep_rx<=0"
  "adv|PASS|+UCIE_PINDEF_SV=trk:lo|$NEED_ADV,ckrep_rx>=1,ckrep_tx<=0,valrep_rx<=0"
  "adv|PASS|+UCIE_PINDEF_RUST=ckp:hi|$NEED_ADV,ckrep_tx>=1,ckrep_rx<=0,valrep_tx<=0"
  "adv|PASS|+UCIE_PINDEF_RUST=ckn:lo|$NEED_ADV,ckrep_tx>=1,ckrep_rx<=0,valrep_tx<=0"
  "adv|PASS|+UCIE_PINDEF_RUST=trk:hi|$NEED_ADV,ckrep_tx>=1,ckrep_rx<=0,valrep_tx<=0"
  "adv|PASS|+UCIE_PINDEF_SV=vld:lo|$NEED_ADV,valrep_rx>=1,valrep_tx<=0,ckrep_rx<=0"
  "adv|PASS|+UCIE_PINDEF_RUST=vld:hi|$NEED_ADV,valrep_tx>=1,valrep_rx<=0,ckrep_tx<=0"
  "adv|PASS|+UCIE_PINDEF_SV=ckp:lo,vld:lo +UCIE_PINDEF_RUST=trk:lo|$NEED_ADV,ckrep_rx>=1,ckrep_tx>=1,valrep_rx>=1"
  "adv|FAIL:UC-CR1|+FAULT=214"
  "adv|FAIL:UC-CR2|+FAULT=215"
  "adv|FAIL:UC-CR3|+FAULT=216"
  "adv|FAIL:UC-CR4|+FAULT=217 +UCIE_PINDEF_SV=ckp:lo"
  "adv|FAIL:UC-CR5|+FAULT=218 +UCIE_PINDEF_SV=ckn:lo"
  "adv|FAIL:UC-CR6|+FAULT=219"
  "adv|FAIL:UC-CR7|+FAULT=220"
  "adv|FAIL:UC-RG5|+FAULT=221 +UCIE_PINDEF_SV=ckp:lo"
  # data lane repair of the x64 SystemVerilog module (round 8, UC-LN2 / UC-LN5 / UC-LN6): STUCKSV = lanes of the module's Transmitter that the Rust Receiver sees stuck (the module repairs
  # onto TRD_P), STUCKRUST = lanes of the Rust Transmitter that the module's Receiver sees stuck (the module follows the Rust die's Apply repair)
  "adv|PASS|+UCIE_STUCKSV=5|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,dlrep_rust_tx<=0,dlrep_sv_rx<=0,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=0|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=31|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=32|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=63|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=5,20|$NEED_ADV,dlrep_sv_tx>=2,dlrep_rust_rx>=2,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=7,40|$NEED_ADV,dlrep_sv_tx>=2,dlrep_rust_rx>=2,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=3,4,33,62|$NEED_ADV,dlrep_sv_tx>=4,dlrep_rust_rx>=4,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKRUST=5|$NEED_ADV,dlrep_rust_tx>=1,dlrep_sv_rx>=1,dlrep_sv_tx<=0,dlrep_rust_rx<=0,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKRUST=0|$NEED_ADV,dlrep_rust_tx>=1,dlrep_sv_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKRUST=31|$NEED_ADV,dlrep_rust_tx>=1,dlrep_sv_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKRUST=32|$NEED_ADV,dlrep_rust_tx>=1,dlrep_sv_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKRUST=63|$NEED_ADV,dlrep_rust_tx>=1,dlrep_sv_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKRUST=5,20|$NEED_ADV,dlrep_rust_tx>=2,dlrep_sv_rx>=2,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKRUST=7,40|$NEED_ADV,dlrep_rust_tx>=2,dlrep_sv_rx>=2,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=3 +UCIE_STUCKRUST=50|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,dlrep_rust_tx>=1,dlrep_sv_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=5 +UCIE_PINDEF_SV=ckp:lo|$NEED_ADV,dlrep_sv_tx>=1,ckrep_rx>=1,trainerrors<=0"
  "advr|PASS|+UCIE_STUCKSV=5|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,trainerrors<=0"
  "advr|PASS|+UCIE_STUCKRUST=40|$NEED_ADV,dlrep_rust_tx>=1,dlrep_sv_rx>=1,trainerrors<=0"
  "advr|PASS|+UCIE_STUCKSV=3,4 +UCIE_STUCKRUST=33,60|$NEED_ADV,dlrep_sv_tx>=2,dlrep_rust_rx>=2,dlrep_rust_tx>=2,dlrep_sv_rx>=2,trainerrors<=0"
  # late failures (MBTRAIN.LINKSPEED error -> MBTRAIN.REPAIR Apply repair), alone and added to an early repair
  "adv|PASS|+UCIE_LATESV=3|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_LATERUST=12|$NEED_ADV,dlrep_rust_tx>=1,dlrep_sv_rx>=1,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKSV=5 +UCIE_LATESV=20|$NEED_ADV,dlrep_sv_tx>=2,dlrep_rust_rx>=2,trainerrors<=0"
  "adv|PASS|+UCIE_STUCKRUST=5 +UCIE_LATERUST=20|$NEED_ADV,dlrep_rust_tx>=2,dlrep_sv_rx>=2,trainerrors<=0"
  "advr|PASS|+UCIE_LATESV=3|$NEED_ADV,dlrep_sv_tx>=1,dlrep_rust_rx>=1,trainerrors<=0"
  "advr|PASS|+UCIE_LATERUST=40|$NEED_ADV,dlrep_rust_tx>=1,dlrep_sv_rx>=1,trainerrors<=0"
  # post-repair test (UCIe 4.0 4.5.3.3.6 MBINIT.REPAIRMB step 6: "If post repair Lane errors are logged in Step 5, the UCIe Module must exit to TRAINERROR"): lane 5 is repaired, then lane 40 fails
  # only in the repeated test (+UCIE_RETESTSV) -> TRAINERROR (trainerrors>=1) and, the defects staying, the retry repairs both lanes
  "adv|PASS|+UCIE_STUCKSV=5 +UCIE_RETESTSV=40|$NEED_ADV,trainerrors>=1,dlrep_sv_tx>=2"
  "advr|PASS|+UCIE_STUCKSV=5 +UCIE_RETESTSV=40|$NEED_ADV,trainerrors>=1,dlrep_sv_tx>=2"
  # 4.5.3.3.6 step 4: more failures than the repair resources cover (three lanes in one group of 32) -> TRAINERROR at once, no repair is announced; the defect heals at the first TRAINERROR
  # (+UCIE_HEALSV), so the retry passes without any repair. The observable is the number of Per Lane ID windows
  # (adv 8, advr 12 on the correct decision: both attempts' first test only; a decision that announced a repair of two lanes first would add the repeated test, one more window, then fail it)
  "adv|PASS|+UCIE_STUCKSV=3,4,5 +UCIE_HEALSV=1|$NEED_ADV,trainerrors>=1,trainerrors<=2,dlrep_sv_tx<=0,id_windows<=8"
  "advr|PASS|+UCIE_STUCKSV=3,4,5 +UCIE_HEALSV=1|$NEED_ADV,trainerrors>=1,trainerrors<=2,dlrep_sv_tx<=0,id_windows<=12"
  # sideband repair (4.5.3.2): PINDEF_SV = defects the Rust die's Receivers see on the module's sideband pins (the Rust die's Result is `sbres_rust`, the module's `sbres_sv`, as
  # Result[3:0] values: 15 = all four combinations, 12 = DATASB dead, 10 = CKSB dead, 3 = DATASBRD dead, 5 = CKSBRD dead)
  "adv|PASS||$NEED_ADV,sbres_rust>=15,sbres_rust<=15,sbres_sv>=15,sbres_sv<=15"
  "adv|PASS|+UCIE_PINDEF_SV=sbd:lo|$NEED_ADV,sbres_rust>=12,sbres_rust<=12,sbres_sv>=15,sbres_sv<=15"
  "adv|PASS|+UCIE_PINDEF_SV=sbd:hi|$NEED_ADV,sbres_rust>=12,sbres_rust<=12,sbres_sv>=15,sbres_sv<=15"
  "adv|PASS|+UCIE_PINDEF_SV=sbck:lo|$NEED_ADV,sbres_rust>=10,sbres_rust<=10,sbres_sv>=15,sbres_sv<=15"
  "adv|PASS|+UCIE_PINDEF_SV=sbck:hi|$NEED_ADV,sbres_rust>=10,sbres_rust<=10,sbres_sv>=15,sbres_sv<=15"
  "adv|PASS|+UCIE_PINDEF_SV=sbdrd:lo|$NEED_ADV,sbres_rust>=3,sbres_rust<=3,sbres_sv>=15,sbres_sv<=15"
  "adv|PASS|+UCIE_PINDEF_SV=sbckrd:hi|$NEED_ADV,sbres_rust>=5,sbres_rust<=5,sbres_sv>=15,sbres_sv<=15"
  "adv|PASS|+UCIE_PINDEF_RUST=sbd:lo|$NEED_ADV,sbres_sv>=12,sbres_sv<=12,sbres_rust>=15,sbres_rust<=15"
  "adv|PASS|+UCIE_PINDEF_RUST=sbck:hi|$NEED_ADV,sbres_sv>=10,sbres_sv<=10,sbres_rust>=15,sbres_rust<=15"
  "adv|PASS|+UCIE_PINDEF_RUST=sbdrd:hi|$NEED_ADV,sbres_sv>=3,sbres_sv<=3,sbres_rust>=15,sbres_rust<=15"
  "adv|PASS|+UCIE_PINDEF_RUST=sbckrd:lo|$NEED_ADV,sbres_sv>=5,sbres_sv<=5,sbres_rust>=15,sbres_rust<=15"
  "adv|PASS|+UCIE_PINDEF_SV=sbd:lo,sbckrd:lo|$NEED_ADV,sbres_rust>=4,sbres_rust<=4,sbres_sv>=15,sbres_sv<=15"
  "adv|PASS|+UCIE_PINDEF_RUST=sbck:lo,sbdrd:hi|$NEED_ADV,sbres_sv>=2,sbres_sv<=2,sbres_rust>=15,sbres_rust<=15"
  "adv|PASS|+UCIE_PINDEF_SV=sbd:lo +UCIE_PINDEF_RUST=sbck:hi|$NEED_ADV,sbres_rust>=12,sbres_rust<=12,sbres_sv>=10,sbres_sv<=10"
  "adv|PASS|+UCIE_PINDEF_SV=sbdrd:lo,sbckrd:hi +UCIE_PINDEF_RUST=sbd:lo,sbck:lo|$NEED_ADV,sbres_rust>=1,sbres_rust<=1,sbres_sv>=8,sbres_sv<=8"
  "adv|PASS|+UCIE_PINDEF_SV=sbck:lo +UCIE_STUCKSV=5 +UCIE_PINDEF_RUST=ckp:lo|$NEED_ADV,sbres_rust>=10,sbres_rust<=10,dlrep_sv_tx>=1,ckrep_tx>=1"
  "adv|FAIL:UC-SR1|+FAULT=225"
  "adv|FAIL:UC-SR2|+FAULT=226"
  "adv|FAIL:UC-SR3|+FAULT=227"
  "adv|FAIL:UC-RG5|+FAULT=228"
  "adv|FAIL:UC-SR3|+FAULT=227 +UCIE_PINDEF_RUST=sbd:lo"
  "adv|FAIL:UC-LN2|+FAULT=222 +UCIE_STUCKSV=5"
  "adv|FAIL:UC-LN5|+FAULT=223 +UCIE_STUCKSV=5"
  "adv|FAIL:UC-LN6|+FAULT=224 +UCIE_STUCKSV=5"
)
# SWEEP=1: the 20-seed sweep of the end-to-end scenarios of rounds 3 / 4 (seeds 1 .. 20: the module starts at a random time after the Rust die and the line flips bits at random
# ticks, `+UCIE_SEED`): the compliance scenarios, the late lane faults and the width degrade; every run keeps the counters it needs. Run it with `RUN_FILTER=UCIE_SEED` to leave the
# 20 plain seeds out, `SKIP_BUILD=1` and the same OUT_ROOT after a normal run.
if [ "${SWEEP:-0}" = 1 ]; then
  for seed in $(seq 1 20); do
    RUNS+=("quick|PASS|+UCIE_COMP=1 +UCIE_SEED=$seed|$NEED_AD,comp_ok>=4,trainerrors<=0")
    RUNS+=("quick|PASS|+UCIE_COMP=2 +UCIE_SEED=$seed|$NEED_AD,comp_ok>=5,trainerrors<=0")
    RUNS+=("quick|PASS|+UCIE_COMP=3 +UCIE_SEED=$seed|$NEED_AD,comp_ok>=3,trainerrors<=0")
    RUNS+=("quick|PASS|+UCIE_COMP=4 +UCIE_SEED=$seed|$NEED_AD,comp_ok>=2,trainerrors<=0")
    RUNS+=("quick|PASS|+UCIE_COMP=5 +UCIE_SEED=$seed|$NEED_AD,comp_ok>=3,trainerrors>=1")
    RUNS+=("quick|PASS|+UCIE_COMP=6 +UCIE_SEED=$seed|$NEED_AD,comp_ok>=3,trainerrors>=1")
    RUNS+=("quick|PASS|+UCIE_COMP=7 +UCIE_SEED=$seed|$NEED_AD,comp_ok>=3,trainerrors>=1")
    RUNS+=("quick|PASS|+UCIE_LATESV=3 +UCIE_SEED=$seed|$NEED_AD,repairs>=2,degrades>=1,trainerrors<=0")
    RUNS+=("quick|PASS|+UCIE_LATERUST=12 +UCIE_SEED=$seed|$NEED_AD,repairs>=2,degrades>=1,trainerrors<=0")
    RUNS+=("x8|PASS|+UCIE_LATERUST=5 +UCIE_SEED=$seed|$NEED_AD,repairs>=2,degrades>=1,trainerrors<=0")
    RUNS+=("adv|PASS|+UCIE_STUCKSV=5,20 +UCIE_SEED=$seed|$NEED_ADV,dlrep_sv_tx>=2,dlrep_rust_rx>=2,trainerrors<=0")
    RUNS+=("adv|PASS|+UCIE_PINDEF_SV=sbd:lo +UCIE_SEED=$seed|$NEED_ADV,sbres_rust>=12,sbres_rust<=12,sbres_sv>=15,sbres_sv<=15")
  done
fi
EXTRA_FILE="$HERE/tools/ucie/runs_extra.txt"
if [ -f "$EXTRA_FILE" ]; then
  while IFS= read -r line; do
    case "$line" in ''|'#'*) ;; *) RUNS+=("$line") ;; esac
  done < "$EXTRA_FILE"
  while IFS= read -r line; do
    case "$line" in 'CONFIG '*) CONFIGS+=("${line#CONFIG }") ;; esac
  done < "$EXTRA_FILE"
fi

WANT=("$@")
selected() {
  [ ${#WANT[@]} -eq 0 ] && return 0
  local w
  for w in "${WANT[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

# ---- builds (sequential: each already uses all cores) ----
declare -A BUILT
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; params=${c#*|}
  selected "$name" || continue
  if [ "${SKIP_BUILD:-0}" != 1 ]; then
    mkdir -p "$OUT_ROOT/$name"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/ucie/build.sh" "$name" "$OUT_ROOT/$name" $params > "$OUT_ROOT/$name/build.log" 2>&1 || { echo "BUILD FAILED: $name (see $OUT_ROOT/$name/build.log)"; echo "BUILD FAILED $name" >> "$SUMMARY"; continue; }
  fi
  [ -x "$OUT_ROOT/$name/obj/Vtb" ] && BUILT[$name]=1
done

# ---- one run ----
run_one() {
  local idx=$1 cfg=$2 expect=$3 plus=$4 need=$5
  local out="$OUT_ROOT/$cfg/run$idx.log" core
  # shellcheck disable=SC2086
  (cd "$OUT_ROOT/$cfg" && prlimit --as=8589934592 -- timeout "$RUN_TIMEOUT" taskset -c "$CPUS" obj/Vtb $plus > "$out" 2>&1)
  local rc=$? res="" got want
  if [ "$expect" = PASS ]; then
    if grep -q '^UCIE E2E PASS' "$out" && ! grep -q 'VIOLATION' "$out"; then
      res=match
      local pl; pl=$(grep '^UCIE E2E PASS' "$out" | tail -1)
      local n
      IFS=',' read -ra NS <<< "$need"
      for n in "${NS[@]}"; do
        [ -z "$n" ] && continue
        if [[ "$n" == *"<="* ]]; then
          # name<=N: a counter that must not exceed N (trainerrors<=0: the link trained without a TRAINERROR detour)
          local nm=${n%%<=*} hi=${n#*<=}
          local v; v=$(echo "$pl" | sed -n "s/.* $nm=\([0-9]*\).*/\1/p")
          if [ -z "$v" ] || [ "$v" -gt "$hi" ]; then res="MISMATCH (counter $nm=${v:-none} > $hi)"; fi
          continue
        fi
        local nm=${n%%>=*} lo=1
        [[ "$n" == *">="* ]] && lo=${n#*>=}
        local v; v=$(echo "$pl" | sed -n "s/.* $nm=\([0-9]*\).*/\1/p")
        if [ -z "$v" ] || [ "$v" -lt "$lo" ]; then res="MISMATCH (counter $nm=${v:-none} < $lo)"; fi
      done
      got=PASS; want=PASS
    else
      res="MISMATCH"; got=$(grep -E '^UCIE (E2E|RULES)' "$out" | tr '\n' ' '); want=PASS
    fi
  else
    want=$(echo "${expect#FAIL:}" | tr ' ' '\n' | sort | tr '\n' ' ' | sed 's/ $//')
    got=$(grep '^UCIE RULES' "$out" | tail -1 | sed 's/^UCIE RULES \[[^]]*\] *//' | tr -s ' ' | sed 's/ $//')
    if grep -q '^UCIE E2E FAIL' "$out" && ! grep -q 'watchdog' "$out" && [ "$got" = "$want" ]; then res=match; else res="MISMATCH"; fi
  fi
  printf '%-6s run%-3s %-40s want=[%s] got=[%s] rc=%s :: %s\n' "$cfg" "$idx" "$plus" "$want" "$got" "$rc" "$res" >> "$SUMMARY"
  echo "$cfg run$idx $plus :: $res"
}

idx=0
nrun=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r cfg expect plus need <<< "$r"
  idx=$((idx + 1))
  selected "$cfg" || continue
  [ -z "${RUN_FILTER:-}" ] || [[ "$r" == *"$RUN_FILTER"* ]] || continue
  [ -n "${BUILT[$cfg]:-}" ] || continue
  run_one "$idx" "$cfg" "$expect" "$plus" "$need" &
  nrun=$((nrun + 1))
  while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do wait -n; done
done
wait

ok=$(grep -c ':: match' "$SUMMARY" || true)
bad=$(grep -c 'MISMATCH\|BUILD FAILED' "$SUMMARY" || true)
echo "ucie runs: $nrun, match: $ok, mismatch: $bad"
[ "$nrun" -gt 0 ] || { echo "no run executed"; exit 1; }
[ "$bad" -eq 0 ] && [ "$ok" -eq "$nrun" ] || exit 1
