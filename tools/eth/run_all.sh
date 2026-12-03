#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every eth end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/eth/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/eth/out), RUN_TIMEOUT (per run, default 600 s), CPUS (taskset list, default 1-15,17-31), SKIP_BUILD=1, ETH_TARGET_PREFIX (Carcilator
#      target dir prefix), JOBS (parallel runs per config, default 4, at most 6).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            "ETH E2E PASS", an empty "ETH RULES" line, no VIOLATION line, every counter named in the run's counter field positive in the PASS line (name>=N: at least N) and
#                   the extra pattern (a grep -E) present in the log
#   FAIL:<IDS>      "E2E FAIL" and the "ETH RULES" line lists EXACTLY the rule ids given: the injected defect was caught by its own rule and by nothing else; a watchdog line is
#                   never a pass of a fault run
# Every run is memory capped (prlimit) and bounded (timeout). Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count; it exits 1 when nothing ran.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/eth/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
CPUS=${CPUS:-1-15,17-31}
JOBS=${JOBS:-4}
[ "$JOBS" -le 6 ] || JOBS=6
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | testbench | build-time parameters
CONFIGS=(
  "link|tb_link|"
  "linkdic|tb_link|-G DIC=1"
  "linkrx|tb_link|-G RXB=1"
  "gmii|tb_xmii|-G IFK=0"
  "mii100|tb_xmii|-G IFK=1 -G RATE=100"
  "mii10|tb_xmii|-G IFK=1 -G RATE=10"
  "miirx|tb_xmii|-G IFK=1 -G RATE=100 -G SIDE=1"
  "mdio|tb_mdio|"
  "ptp|tb_ptp|"
  "ptpgmii|tb_xmii|-G IFK=0 -G PTP=1"
  "ptpmii|tb_xmii|-G IFK=1 -G RATE=100 -G PTP=1"
  "lf|tb_lf|"
  "lf127|tb_lf|-G GAPT=127 -G K=3"
  "lf128|tb_lf|-G GAPT=128 -G K=3"
  "fec|tb_fec|"
  "eee|tb_eee|"
  "eeeearly|tb_eee|-G REQ_LEN=150000"
  "dme|tb_dme|-G SCR=0 -G NP=40"
  "an|tb_dme|-G SCR=1 -G NP=16"
  "merge|tb_merge|"
  "train|tb_train|"
  "p200|tb_p119|-G CFG=0 -G PAIRS=6200 -G PERIOD=2048"
  "p200p2047|tb_p119|-G CFG=0 -G PAIRS=4200 -G PERIOD=2047"
  "p200p2049|tb_p119|-G CFG=0 -G PAIRS=4200 -G PERIOD=2049"
  "p400|tb_p119|-G CFG=1 -G PAIRS=12300 -G PERIOD=4096"
  "p800f0|tb_p119|-G CFG=2 -G PAIRS=12300 -G PERIOD=4096"
  "p800f1|tb_p119|-G CFG=3 -G PAIRS=12300 -G PERIOD=4096"
  "rs25|tb_rs25|-G MAXC=2200"
  "rs25p1023|tb_rs25|-G CWP=1023 -G MAXC=1200"
  "rs25p1025|tb_rs25|-G CWP=1025 -G MAXC=1200"
  "rs528|tb_rsfec|-G N=528 -G MAXC=8300"
  "rs544|tb_rsfec|-G N=544 -G MAXC=8300"
  "rs528p4095|tb_rsfec|-G N=528 -G ML_PERIOD=16379 -G MAXC=4300"
  "rs528p4097|tb_rsfec|-G N=528 -G ML_PERIOD=16387 -G MAXC=4300"
  "ml4|tb_ml|-G LANES=4 -G MAXR=50000"
  "ml4rot|tb_ml|-G LANES=4 -G ROT=1 -G SKEW_LANE=2 -G SKEW_N=28 -G MAXR=50000"
  "ml4skew|tb_ml|-G LANES=4 -G SKEW_LANE=2 -G SKEW_N=29 -G MAXR=50000"
  "ml20|tb_ml|-G LANES=20 -G MAXR=50000"
  "ml20rot|tb_ml|-G LANES=20 -G ROT=7 -G SKEW_LANE=13 -G SKEW_N=14 -G MAXR=50000"
  "ml20skew|tb_ml|-G LANES=20 -G SKEW_LANE=13 -G SKEW_N=15 -G MAXR=50000"
  "pcs|tb_pcs|"
  "pcsidle|tb_pcs|-G FRAMES=0"
  "pcsrx|tb_pcsrx|-G MISALIGN=17 -G BLOCKS=3000"
  "pcsrx0|tb_pcsrx|-G MISALIGN=0 -G BLOCKS=3000"
  "pcsber|tb_pcsrx|-G MISALIGN=5 -G BLOCKS=30000 -G INJECT_AT=2000 -G INJECT_N=16 -G INJECT_STEP=3"
  "pcsber15|tb_pcsrx|-G MISALIGN=5 -G BLOCKS=30000 -G INJECT_AT=2000 -G INJECT_N=15 -G INJECT_STEP=3"
  "pcslose|tb_pcsrx|-G MISALIGN=5 -G BLOCKS=6000 -G INJECT_AT=2000 -G INJECT_N=16 -G INJECT_STEP=1 -G INJECT_ALIGN=1"
  "pcskeep|tb_pcsrx|-G MISALIGN=5 -G BLOCKS=6000 -G INJECT_AT=2000 -G INJECT_N=15 -G INJECT_STEP=1 -G INJECT_ALIGN=1"
  "pcstp|tb_pcsrx|-G TP=1 -G TPZ=1 -G BLOCKS=3000 -G INJECT_KIND=1 -G INJECT_AT=1000 -G INJECT_N=5 -G INJECT_STEP=7"
  "pcstp2|tb_pcsrx|-G TP=1 -G TPZ=0 -G MISALIGN=0 -G BLOCKS=3000 -G INJECT_KIND=1 -G INJECT_AT=700 -G INJECT_N=9 -G INJECT_STEP=100"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated) | extra grep -E pattern
NEED="a_frames>=16,b_frames>=5,pause>=1,pfc>=1"
HELD="ETH TB: A sent=16 .* held=[1-9][0-9]*"
RUNS=(
  "link|PASS||$NEED|$HELD"
  "linkdic|PASS||$NEED|$HELD"
  "link|FAIL:ETH-M5|+FAULT=1"
  "link|FAIL:ETH-M1|+FAULT=2"
  "link|FAIL:ETH-M2|+FAULT=3"
  "link|FAIL:ETH-M3|+FAULT=4"
  "link|FAIL:ETH-M4|+FAULT=5"
  "link|FAIL:ETH-M6|+FAULT=7"
  "link|FAIL:ETH-M7|+FAULT=8"
  "link|FAIL:ETH-M8|+FAULT=9"
  "link|FAIL:ETH-M10|+FAULT=10"
  "link|FAIL:ETH-M11|+FAULT=11"
  "link|FAIL:ETH-M12|+FAULT=12"
  "link|FAIL:ETH-M13|+FAULT=13"
  "link|FAIL:ETH-M14|+FAULT=14"
  "link|FAIL:ETH-M15|+FAULT=15"
  "link|FAIL:ETH-M16|+FAULT=16"
  "link|FAIL:ETH-M17|+FAULT=17"
  "link|FAIL:ETH-M18|+FAULT=18"
  "link|FAIL:ETH-X7|+FAULT=6"
  "link|FAIL:ETH-X1|+FAULT=19"
  "link|FAIL:ETH-X2|+FAULT=20"
  "link|FAIL:ETH-X3|+FAULT=21"
  "link|FAIL:ETH-X4|+FAULT=22"
  "link|FAIL:ETH-X5|+FAULT=23"
  "link|FAIL:ETH-X6|+FAULT=24"
  "link|FAIL:ETH-U1|+FAULT=30"
  "linkdic|FAIL:ETH-X7|+FAULT=6"
  "linkrx|PASS||$NEED|$HELD"
  "linkrx|FAIL:ETH-X8|+FAULT=25"
  "gmii|PASS||frames>=16,clocks>=1000"
  "gmii|PASS|+TX_DLY_PS=500|frames>=16"
  "gmii|FAIL:ETH-G5|+TX_DLY_PS=499"
  "gmii|PASS|+TX_DLY_PS=5500|frames>=16"
  "gmii|FAIL:ETH-G4|+TX_DLY_PS=5501"
  "gmii|FAIL:ETH-G2|+CLK_HI_PS=4001"
  "gmii|FAIL:ETH-G1,ETH-G2|+CLK_HI_PS=4300 +CLK_LO_PS=4300"
  "gmii|PASS|+CLK_HI_PS=2500 +CLK_LO_PS=5500|frames>=16"
  "gmii|FAIL:ETH-G3|+CLK_HI_PS=2499 +CLK_LO_PS=5501"
  "gmii|FAIL:ETH-M1|+FAULT=26"
  "gmii|FAIL:ETH-M9|+FAULT=27"
  "gmii|FAIL:ETH-G6|+FAULT=28"
  "mii100|PASS||frames>=16,clocks>=10000"
  "mii100|PASS|+TX_DLY_PS=25000|frames>=16"
  "mii100|FAIL:ETH-I3|+TX_DLY_PS=25001"
  "mii100|FAIL:ETH-I1|+CLK_HI_PS=20004 +CLK_LO_PS=20004"
  "mii100|PASS|+CLK_HI_PS=14000 +CLK_LO_PS=26000|frames>=16"
  "mii100|FAIL:ETH-I2|+CLK_HI_PS=13999 +CLK_LO_PS=26001"
  "mii100|FAIL:ETH-M1|+FAULT=26"
  "mii100|FAIL:ETH-M9|+FAULT=27"
  "mii100|FAIL:ETH-I5|+FAULT=28"
  "mii100|FAIL:ETH-I4|+FAULT=29"
  "mii10|PASS||frames>=16,clocks>=10000"
  "mii10|FAIL:ETH-I3|+TX_DLY_PS=25001"
  "miirx|PASS||frames>=16,clocks>=10000"
  "miirx|PASS|+TX_DLY_PS=10000|frames>=16"
  "miirx|PASS|+TX_DLY_PS=30000|frames>=16"
  "miirx|FAIL:ETH-I7|+TX_DLY_PS=9999"
  "miirx|FAIL:ETH-I6|+TX_DLY_PS=30001"
  "mdio|PASS||frames>=25,c45>=10,c22>=12|ETH TB: MDIO script transactions=25 bad=0"
  "mdio|PASS|+STA_D_PS=10000|frames>=25|ETH TB: MDIO script transactions=25 bad=0"
  "mdio|PASS|+STA_D_PS=390000|frames>=25|ETH TB: MDIO script transactions=25 bad=0"
  "mdio|PASS|+PHY_D_PS=300000|frames>=25|ETH TB: MDIO script transactions=25 bad=0"
  "mdio|PASS|+MDC_HIGH_PS=160000 +MDC_LOW_PS=240000|frames>=25|ETH TB: MDIO script transactions=25 bad=0"
  "mdio|FAIL:ETH-D1|+FAULT=1"
  "mdio|FAIL:ETH-D2|+FAULT=2"
  "mdio|FAIL:ETH-D3|+FAULT=3"
  "mdio|FAIL:ETH-D4|+STA_D_PS=390001 +MDC_HIGH_PS=200000 +MDC_LOW_PS=200000"
  "mdio|FAIL:ETH-D5|+STA_D_PS=9999"
  "mdio|FAIL:ETH-D6|+PHY_D_PS=300001"
  "mdio|FAIL:ETH-D7|+MDC_HIGH_PS=200000 +MDC_LOW_PS=199999"
  "mdio|FAIL:ETH-D8|+MDC_HIGH_PS=159999 +MDC_LOW_PS=240001"
  "ptp|PASS||sync>=2,sync2>=2,followup>=2,delay_req>=2,delay_resp>=1"
  "ptp|FAIL:ETH-T6|+FAULT=60"
  "ptp|FAIL:ETH-T7|+FAULT=61"
  "ptp|FAIL:ETH-T7|+FAULT=62"
  "ptp|FAIL:ETH-T8|+FAULT=63"
  "ptp|FAIL:ETH-T5|+FAULT=64"
  "ptp|FAIL:ETH-T3|+FAULT=65"
  "ptp|FAIL:ETH-T2|+FAULT=66"
  "ptp|FAIL:ETH-T1|+FAULT=67"
  "ptp|FAIL:ETH-T4|+FAULT=68"
  "ptpgmii|PASS||sync>=2,sync2>=2,followup>=2"
  "ptpgmii|FAIL:ETH-T6|+FAULT=60"
  "ptpgmii|FAIL:ETH-T7|+FAULT=61"
  "ptpgmii|FAIL:ETH-T7|+FAULT=62"
  "ptpgmii|FAIL:ETH-T3|+FAULT=65"
  "ptpgmii|FAIL:ETH-T2|+FAULT=66"
  "ptpgmii|FAIL:ETH-T1|+FAULT=67"
  "ptpgmii|FAIL:ETH-T4|+FAULT=68"
  "ptpmii|PASS||sync>=2,sync2>=2,followup>=2"
  "ptpmii|FAIL:ETH-T6|+FAULT=60"
  "ptpmii|FAIL:ETH-T7|+FAULT=61"
  "lf|PASS||local>=300,remote>=300,li>=300,recovered>=1,kept>=300"
  "lf|FAIL:ETH-X9|+FAULT=70"
  "lf|FAIL:ETH-X10|+FAULT=71"
  "lf|FAIL:ETH-X10|+FAULT=72"
  "lf127|PASS||local>=500,remote>=500,li>=500,recovered>=1,kept>=500"
  "lf127|FAIL:ETH-X9|+FAULT=70"
  "lf128|PASS||local>=100,recovered>=1|local=128 remote=128 li=128 recovered=1 kept=126"
  "lf128|FAIL:ETH-X9|+FAULT=70"
  "fec|PASS||frames>=16,fec_blocks>=30,good>=30"
  "fec|FAIL:ETH-F1|+FAULT=90"
  "fec|FAIL:ETH-F2|+FAULT=91"
  "fec|FAIL:ETH-F3|+FAULT=92"
  "ml4|PASS||markers>=12,rounds>=30000"
  "ml4|FAIL:ETH-L1|+FAULT=80"
  "ml4|FAIL:ETH-L2|+FAULT=81"
  "ml4|FAIL:ETH-L3|+FAULT=82"
  "ml4|FAIL:ETH-L4|+FAULT=83"
  "ml4rot|PASS||markers>=12,rounds>=30000"
  "ml4skew|FAIL:ETH-L5"
  "ml20|PASS||markers>=60,rounds>=30000"
  "ml20|FAIL:ETH-L1|+FAULT=80"
  "ml20|FAIL:ETH-L2|+FAULT=81"
  "ml20|FAIL:ETH-L3|+FAULT=82"
  "ml20|FAIL:ETH-L4|+FAULT=83"
  "ml20rot|PASS||markers>=60,rounds>=30000"
  "ml20skew|FAIL:ETH-L5"
  "rs528|PASS||codewords>=8300,am_groups>=3,blocks>=400000"
  "rs528|FAIL:ETH-S1|+FAULT=100"
  "rs528|FAIL:ETH-S2|+FAULT=101"
  "rs528|FAIL:ETH-S3|+FAULT=102"
  "rs528|FAIL:ETH-S4|+FAULT=103"
  "rs528|FAIL:ETH-S6|+FAULT=104"
  "rs528|FAIL:ETH-S7|+FAULT=105"
  "rs544|PASS||codewords>=8300,am_groups>=3,blocks>=400000"
  "rs544|FAIL:ETH-S1|+FAULT=100"
  "rs544|FAIL:ETH-S3|+FAULT=102"
  "rs528p4095|FAIL:ETH-S5"
  "rs528p4097|FAIL:ETH-S5"
  "rs25|PASS||codewords>=2200,markers>=3,blocks>=100000"
  "rs25|FAIL:ETH-Q1|+FAULT=110"
  "rs25|FAIL:ETH-Q2|+FAULT=111"
  "rs25|FAIL:ETH-Q3|+FAULT=112"
  "rs25p1023|FAIL:ETH-Q4"
  "rs25p1025|FAIL:ETH-Q4"
  "eee|PASS||sleeps>=1,quiets>=2,refreshes>=1,wakes>=2,lpi_blocks>=100"
  "eee|FAIL:ETH-E5|+FAULT=120"
  "eee|FAIL:ETH-E6|+FAULT=121"
  "eee|FAIL:ETH-E5|+FAULT=122"
  "eee|FAIL:ETH-E6|+FAULT=123"
  "eee|PASS|+TSL=766|sleeps>=1,quiets>=2"
  "eee|PASS|+TSL=796|sleeps>=1,quiets>=2"
  "eee|FAIL:ETH-E1|+TSL=765"
  "eee|FAIL:ETH-E1|+TSL=797"
  "eee|PASS|+TWL=1704|sleeps>=1,wakes>=2"
  "eee|PASS|+TWL=1734|sleeps>=1,wakes>=2"
  "eee|FAIL:ETH-E4|+TWL=1703"
  "eee|FAIL:ETH-E4|+TWL=1735"
  "eee|PASS|+T1U=172|sleeps>=1,wakes>=2"
  "eee|PASS|+T1U=203|sleeps>=1,wakes>=2"
  "eee|FAIL:ETH-E3|+T1U=171"
  "eee|FAIL:ETH-E3|+T1U=204"
  "eee|PASS|+TQL=265625|quiets>=2,refreshes>=1"
  "eee|PASS|+TQL=281250|quiets>=2,refreshes>=1"
  "eee|FAIL:ETH-E2|+TQL=265624"
  "eee|FAIL:ETH-E2|+TQL=281251"
  "eeeearly|PASS||sleeps>=1,quiets>=1,wakes>=1"
  "dme|PASS||pages_a>=36,pages_b>=36"
  "dme|PASS|+DEL1=13000 +DEL2=12600|pages_a>=36"
  "dme|PASS|+DEL1=12600 +DEL2=13000|pages_a>=36"
  "dme|FAIL:ETH-A2|+DEL1=13001 +DEL2=12599"
  "dme|FAIL:ETH-A2|+DEL1=12599 +DEL2=13001"
  "dme|PASS|+CJ=200|pages_a>=36"
  "dme|FAIL:ETH-A3|+CJ=201"
  "dme|PASS|+DOFF=3000|pages_a>=36"
  "dme|PASS|+DOFF=3400|pages_a>=36"
  "dme|FAIL:ETH-A4|+DOFF=2999"
  "dme|FAIL:ETH-A4|+DOFF=3401"
  "dme|PASS|+GEND=6800|pages_a>=36"
  "dme|PASS|+GEND=6000|pages_a>=36"
  "dme|FAIL:ETH-A6|+GEND=6801"
  "dme|FAIL:ETH-A6|+GEND=5999"
  "dme|PASS|+SPANX=33|pages_a>=36"
  "dme|PASS|+SPANX=-33|pages_a>=36"
  "dme|FAIL:ETH-A7|+SPANX=34"
  "dme|FAIL:ETH-A7|+SPANX=-34"
  "dme|FAIL:ETH-A7|+T1=3201 +DEL1=12804 +DEL2=12804 +DOFF=3201 +GEND=6402"
  "dme|FAIL:ETH-A1|+FAULT=140"
  "dme|FAIL:ETH-A8|+FAULT=141"
  "an|PASS||pages_a>=14,pages_b>=14"
  "an|FAIL:ETH-A9|+FAULT=150"
  "an|FAIL:ETH-A9|+FAULT=151"
  "an|FAIL:ETH-A10|+FAULT=152"
  "an|FAIL:ETH-A10|+FAULT=153"
  "an|FAIL:ETH-A11|+FAULT=154"
  "an|FAIL:ETH-A11|+FAULT=155"
  "merge|PASS||preemptable>=10,express>=8,continuations>=8,verifies>=1,responds>=1"
  "merge|FAIL:ETH-V1|+FAULT=130"
  "merge|FAIL:ETH-V2|+FAULT=131"
  "merge|FAIL:ETH-V3|+FAULT=132"
  "merge|FAIL:ETH-V4|+FAULT=133"
  "merge|FAIL:ETH-V5|+FAULT=134"
  "merge|PASS|+RESP=15625|responds>=1"
  "merge|FAIL:ETH-V6|+RESP=15626"
  "merge|PASS|+VN=2 +VGAP=125000 +RESP=125200|verifies>=2,responds>=1"
  "merge|PASS|+VN=2 +VGAP=187500 +RESP=187700|verifies>=2,responds>=1"
  "merge|FAIL:ETH-V6|+VN=2 +VGAP=124999 +RESP=125199"
  "merge|FAIL:ETH-V6|+VN=2 +VGAP=187501 +RESP=187701"
  "merge|FAIL:ETH-V6|+VN=4 +VGAP=156250 +RESP=0"
  "train|PASS||frames_a>=28,frames_b>=28,handshakes>=3,lock_a>=1,lock_b>=1"
  "train|FAIL:ETH-R1|+FAULT=160"
  "train|FAIL:ETH-R2|+FAULT=161"
  "train|FAIL:ETH-R3|+FAULT=162"
  "train|FAIL:ETH-R4|+FAULT=163"
  "train|FAIL:ETH-R5|+FAULT=164"
  "train|FAIL:ETH-R6|+FAULT=165"
  "train|FAIL:ETH-R7|+FAULT=166"
  "p200|PASS||pairs>=6200,am_groups>=3"
  "p200|FAIL:ETH-N1|+FAULT=170"
  "p200|FAIL:ETH-N3|+FAULT=172"
  "p200|FAIL:ETH-N4|+FAULT=173"
  "p200|FAIL:ETH-N5|+FAULT=174"
  "p200p2047|FAIL:ETH-N2"
  "p200p2049|FAIL:ETH-N2"
  "p400|PASS||pairs>=12300,am_groups>=3"
  "p400|FAIL:ETH-N4|+FAULT=173"
  "p400|FAIL:ETH-N5|+FAULT=174"
  "p800f0|PASS||pairs>=12300,am_groups>=3"
  "p800f1|PASS||pairs>=12300,am_groups>=3"
  "pcs|PASS||frames>=16,blocks>=1000"
  "pcs|FAIL:ETH-P1|+FAULT=40"
  "pcs|FAIL:ETH-P2|+FAULT=41"
  "pcs|FAIL:ETH-P3|+FAULT=42"
  "pcs|FAIL:ETH-P4|+FAULT=43"
  "pcs|FAIL:ETH-P5|+FAULT=44"
  "pcs|FAIL:ETH-P6|+FAULT=45"
  "pcsidle|PASS||blocks>=300"
  "pcsidle|FAIL:ETH-P7|+FAULT=46"
  "pcsrx|PASS||locks>=1,slips>=1,col_cmp>=2000"
  "pcsrx|FAIL:ETH-P8|+FAULT=50"
  "pcsrx0|PASS||locks>=1,col_cmp>=2000"
  "pcsber|PASS||locks>=1,hi_ber>=1,col_cmp>=1000"
  "pcsber15|PASS||locks>=1,col_cmp>=1000"
  "pcsber15|FAIL:ETH-P9|+FAULT=51"
  "pcslose|PASS||locks>=2,slips>=5"
  "pcskeep|PASS||locks>=1,col_cmp>=1000"
  "pcstp|PASS||blocks>=3000"
  "pcstp|FAIL:ETH-P10|+FAULT=52"
  "pcstp2|PASS||blocks>=3000"
)

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

# judge <log> <expect> <need> <extra>: prints "match" or "MISMATCH (...)"
judge() {
  local log=$1 expect=$2 need=$3 extra=$4 res
  local rules pass fail dog
  rules=$(grep -m1 '^ETH RULES' "$log" | sed 's/^ETH RULES \[[^]]*\] *//')
  pass=$(grep -c -E '^ETH E2E PASS' "$log"); fail=$(grep -c -E '^ETH E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && [ -z "$rules" ] && ! grep -q -E 'VIOLATION|scoreboard' "$log"; then
        res="match"
        for k in $(echo "$need" | tr ',' ' '); do
          min=1
          case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
          v=$(grep -m1 -E '^ETH E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
        done
        if [ "$res" = match ] && [ -n "$extra" ] && ! grep -q -E -e "$extra" "$log"; then res="MISMATCH (pattern '$extra' not in the log)"; fi
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids
      ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' '\n' | LC_ALL=C sort | tr '\n' ' ' | sed 's/ $//')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  echo "$res"
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  IFS='|' read -r name tb args <<< "$c"
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($tb $args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/eth/build.sh" "$tb" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  # the runs of this config, JOBS at a time
  pids=(); logs=(); lines=()
  flush() {
    local i
    for i in "${!pids[@]}"; do wait "${pids[$i]}" 2>/dev/null; done
    pids=()
  }
  idx=0
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need extra <<< "$r"
    [ "$rc" = "$name" ] || continue
    log="$OUT_ROOT/$name.s${SEED:-0}.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
    # SEED=n (a sweep): every run gets +SEED=n, which changes payloads, gaps, start delays and pin delays inside their legal ranges; every expectation stays the same
    # shellcheck disable=SC2086
    ( taskset -c "$CPUS" prlimit --as=8589934592 -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs +ETH_QUIET ${SEED:+"+SEED=$SEED"} > "$log" 2>&1 ) &
    pids+=($!); logs+=("$log|$expect|$need|${extra:-}|$name $pargs")
    idx=$((idx+1))
    if [ ${#pids[@]} -ge "$JOBS" ]; then flush; fi
  done
  flush
  for e in "${logs[@]}"; do
    IFS='|' read -r log expect need extra label <<< "$e"
    res=$(judge "$log" "$expect" "$need" "$extra")
    echo "$label -> expect $expect: $res" | tee -a "$SUMMARY"
    case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)) ;; esac
    grep -m2 -E '^ETH E2E (PASS|FAIL)' "$log" | sed 's/^/    /' | cut -c1-220 | tee -a "$SUMMARY"
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
