#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every DisplayPort end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/dp/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/dp2/out), CPUS (default 1-15,17-31), PAR (parallel runs, default 6), RUN_TIMEOUT (per run, default 900 s), SKIP_BUILD=1.
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "DP E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "DP E2E FAIL" and the line "DP RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/dp2/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
PAR=${PAR:-6}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters. SYM_PS is the symbol clock period (ps) of the rate: 6173 RBR, 3704 HBR, 1852 HBR2, 1235 HBR3 (one symbol per lane per clock)
CONFIGS=(
  "l4h3|-G LANES=4 -G RATE=30 -G SYM_PS=1235"
  "l4h2|-G LANES=4 -G RATE=20 -G SYM_PS=1852 -G SINK_RATE=20"
  "l4h|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10"
  "l4r|-G LANES=4 -G RATE=6 -G SYM_PS=6173 -G SINK_RATE=6"
  "l2h2|-G LANES=2 -G SINK_LANES=2 -G RATE=20 -G SYM_PS=1852 -G SINK_RATE=20"
  "l2r|-G LANES=2 -G SINK_LANES=2 -G RATE=6 -G SYM_PS=6173 -G SINK_RATE=6"
  "l1h|-G LANES=1 -G SINK_LANES=1 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10"
  "l1h3|-G LANES=1 -G SINK_LANES=1 -G RATE=30 -G SYM_PS=1235"
  "fb|-G LANES=4 -G RATE=30 -G SYM_PS=1852 -G SINK_RATE=30 -G CR_MAX_RATE=10 -G EQ_MAX_RATE=10"
  "probe|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G PROBE=1"
  "mst|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G MST=1 -G FRAMES=0"
  "sdp|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G SDP=1"
  "lr|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G EQ_MAX_LANES=2 -G FRAMES=0"
  "lr1|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G CR_MAX_RATE=6 -G EQ_MAX_LANES=1 -G FRAMES=0"
  "tps3|-G LANES=4 -G RATE=20 -G SYM_PS=1852 -G SINK_RATE=20 -G TPS4=0"
  "tps2|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G TPS4=0 -G TPS3=0"
  "rd|-G LANES=4 -G RATE=20 -G SYM_PS=1852 -G SINK_RATE=20 -G RD_INTERVAL=1"
  "g10|-G CODING=1 -G LANES=4 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20"
  "g20|-G CODING=1 -G LANES=4 -G RATE=2 -G SYM_PS=1600 -G SINK_RATE=20"
  "g13x2|-G CODING=1 -G LANES=2 -G SINK_LANES=2 -G RATE=4 -G SYM_PS=2370 -G SINK_RATE=20"
  "g10x1|-G CODING=1 -G LANES=1 -G SINK_LANES=1 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20"
  "g20fb|-G CODING=1 -G LANES=4 -G RATE=2 -G SYM_PS=1600 -G SINK_RATE=20 -G CR_MAX_RATE=1 -G EQ_MAX_RATE=1"
  "v10|-G CODING=1 -G VIDEO=1 -G LANES=4 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20"
  "v135|-G CODING=1 -G VIDEO=1 -G LANES=4 -G RATE=4 -G SYM_PS=2370 -G SINK_RATE=20"
  "v20|-G CODING=1 -G VIDEO=1 -G LANES=4 -G RATE=2 -G SYM_PS=1600 -G SINK_RATE=20"
  "v135x2|-G CODING=1 -G VIDEO=1 -G LANES=2 -G SINK_LANES=2 -G RATE=4 -G SYM_PS=2370 -G SINK_RATE=20"
  "v10x1|-G CODING=1 -G VIDEO=1 -G LANES=1 -G SINK_LANES=1 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20 -G LFRAMES=2"
  "fec4|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G FEC=1 -G FECBLKS=5888"
  "fec2|-G LANES=2 -G SINK_LANES=2 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G FEC=1 -G FECBLKS=5888"
  "fec1|-G LANES=1 -G SINK_LANES=1 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G FEC=1 -G FECBLKS=2944"
  "sdpa4|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G SDP=2"
  "sdpa2|-G LANES=2 -G SINK_LANES=2 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G SDP=2"
  "sdpa1|-G LANES=1 -G SINK_LANES=1 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G SDP=2"
  "mstv|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G MST=1 -G MSTVID=1 -G MSTECF=2 -G MSTMTPS=2300 -G FRAMES=0"
  "lt2|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G LTTPR=2 -G LTTPR_US=340"
  "lt1|-G LANES=2 -G SINK_LANES=2 -G RATE=20 -G SYM_PS=1852 -G SINK_RATE=20 -G LTTPR=1 -G LTTPR_US=340"
  "lt3r|-G LANES=4 -G RATE=10 -G SYM_PS=3704 -G SINK_RATE=10 -G LTTPR=3 -G LTTPR_US=340 -G LTTPR_RDI=1"
  "lg2|-G CODING=1 -G VIDEO=1 -G LANES=4 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20 -G LTTPR=2 -G LTTPR_US=340"
  "lg1r|-G CODING=1 -G VIDEO=1 -G LANES=2 -G SINK_LANES=2 -G RATE=4 -G SYM_PS=2370 -G SINK_RATE=20 -G LTTPR=1 -G LTTPR_US=340 -G LTTPR_RDI=1"
  "f10x4|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=4 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20"
  "f10x2|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=2 -G SINK_LANES=2 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20"
  "f10x1|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=1 -G SINK_LANES=1 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20 -G LFRAMES=2"
  "f135x4|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=4 -G RATE=4 -G SYM_PS=2370 -G SINK_RATE=20"
  "f135x2|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=2 -G SINK_LANES=2 -G RATE=4 -G SYM_PS=2370 -G SINK_RATE=20"
  "f135x1|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=1 -G SINK_LANES=1 -G RATE=4 -G SYM_PS=2370 -G SINK_RATE=20 -G LFRAMES=2"
  "f20x4|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=4 -G RATE=2 -G SYM_PS=1600 -G SINK_RATE=20"
  "f20x2|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=2 -G SINK_LANES=2 -G RATE=2 -G SYM_PS=1600 -G SINK_RATE=20"
  "f20x1|-G CODING=1 -G VIDEO=1 -G FEC128=1 -G LANES=1 -G SINK_LANES=1 -G RATE=2 -G SYM_PS=1600 -G SINK_RATE=20 -G LFRAMES=2"
  "f10i|-G CODING=1 -G FEC128=1 -G LANES=4 -G RATE=1 -G SYM_PS=3200 -G SINK_RATE=20"
  "f20i1|-G CODING=1 -G FEC128=1 -G LANES=1 -G SINK_LANES=1 -G RATE=2 -G SYM_PS=1600 -G SINK_RATE=20"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
NEED="frames,lines,idle_seqs,aux_bursts"
NEEDG="aux_bursts,syncs,data_syms,ctl_syms"
NEEDV="aux_bursts,syncs,data_syms,ctl_syms,lframes>=2"
NEEDF="$NEED,fec_blocks>=5800,fec_en,fec_dis,fec_reads"
NEEDR="aux_bursts,syncs,data_syms,ctl_syms,lframes>=2,rs_blocks>=40,rs_frames>=10"
NEEDRI="aux_bursts,syncs,data_syms,ctl_syms,rs_blocks>=2000,rs_frames>=200"
NEEDL="$NEED,lttpr_hops>=2"
NEEDLG="aux_bursts,syncs,data_syms,ctl_syms,lframes>=2,lttpr_hops>=1"
NEEDF1="$NEED,fec_blocks>=2900,fec_en,fec_dis,fec_reads"
RUNS=(
  "l4h3|PASS||$NEED"
  "l4h2|PASS||$NEED"
  "l4h|PASS||$NEED"
  "l4r|PASS||$NEED"
  "l2h2|PASS||$NEED"
  "l2r|PASS||$NEED"
  "l1h|PASS||$NEED"
  "l1h3|PASS||$NEED"
  "fb|PASS||$NEED"
  "probe|PASS||$NEED"
  "probe|FAIL:DP-D1|+DP_SINKFAULT=1"
  "probe|FAIL:DP-X8|+DP_SINKFAULT=2"
  "probe|FAIL:DP-X5|+DP_SINKFAULT=10"
  "probe|FAIL:DP-X7|+DP_SINKFAULT=11"
  "mst|PASS||mst_ok>=300,acts>=1,aux_bursts>=20"
  "mst|FAIL:DP-T3|+FAULT=36"
  "mst|FAIL:DP-T6|+FAULT=38"
  "mst|FAIL:DP-T9|+FAULT=39"
  "mst|FAIL:DP-T11|+FAULT=40"
  "sdp|PASS||$NEED,sdp_ok>=3"
  "sdp|FAIL:DP-S1|+FAULT=28"
  "sdp|FAIL:DP-S2|+FAULT=29"
  "lr|PASS||idle_seqs,aux_bursts"
  "lr1|PASS||idle_seqs,aux_bursts"
  "tps3|PASS||$NEED"
  "tps2|PASS||$NEED"
  "rd|PASS||$NEED"
  "l4h|PASS|+DP_IRQ=50|$NEED"
  "g10|PASS||$NEEDG"
  "g20|PASS||$NEEDG"
  "g13x2|PASS||$NEEDG"
  "g10x1|PASS||$NEEDG"
  "g20fb|PASS||$NEEDG"
  "l4h|FAIL:DP-L1|+FAULT=1"
  "l4h|FAIL:DP-L3|+FAULT=2"
  "l4h|FAIL:DP-L4|+FAULT=3"
  "l4h|FAIL:DP-L5|+FAULT=4"
  "l4h|FAIL:DP-L12|+FAULT=5"
  "l4h|FAIL:DP-L13|+FAULT=6"
  "l4h|FAIL:DP-D5|+FAULT=7"
  "l4h|FAIL:DP-L11|+FAULT=8"
  "l4h|FAIL:DP-H3|+FAULT=9"
  "l4h|FAIL:DP-D4|+FAULT=10"
  "l4h|FAIL:DP-L7|+FAULT=11"
  "l4h|FAIL:DP-M2|+FAULT=16"
  "l4h|FAIL:DP-M5|+FAULT=17"
  "l4h|FAIL:DP-M6|+FAULT=18"
  "l4h|FAIL:DP-M7|+FAULT=19"
  "l4h|FAIL:DP-M9|+FAULT=21"
  "l4h|FAIL:DP-M11|+FAULT=22"
  "l4h|FAIL:DP-M12|+FAULT=23"
  "l4h|FAIL:DP-M13|+FAULT=24"
  "l4h|FAIL:DP-M6|+FAULT=25"
  "l4h|FAIL:DP-M1|+FAULT=26"
  "l4h|FAIL:DP-M3|+FAULT=27"
  "l4h|FAIL:DP-A2|+FAULT=32"
  "l4h|FAIL:DP-A4|+FAULT=33"
  "l4h|FAIL:DP-A1|+FAULT=34"
  "l4h|FAIL:DP-D6|+DP_SINKFAULT=3"
  "l4h|FAIL:DP-D2|+DP_SINKFAULT=4"
  "l4h|FAIL:DP-D7|+DP_SINKFAULT=5 +DP_SETTLE=8000"
  "l4h|FAIL:DP-X12|+DP_SINKFAULT=7"
  "l4h|FAIL:DP-X6|+DP_SINKFAULT=9"
  "l4h|FAIL:DP-A7|+DP_SLOWREPLY"
  "l4h|FAIL:DP-H1|+DP_HPDGLITCH"
  "v10|PASS||$NEEDV"
  "v135|PASS||$NEEDV"
  "v20|PASS||$NEEDV"
  "v135x2|PASS||$NEEDV"
  "v10x1|PASS||$NEEDV"
  "v10|FAIL:DP-V1|+FAULT=64"
  "v10|FAIL:DP-V2|+FAULT=65"
  "v10|FAIL:DP-V3|+FAULT=66"
  "v10|FAIL:DP-V4|+FAULT=68"
  "v10|FAIL:DP-V5|+FAULT=69"
  "v10|FAIL:DP-V6|+FAULT=70"
  "v10|FAIL:DP-V6|+FAULT=71"
  "v10|FAIL:DP-G6|+FAULT=72"
  "v10|FAIL:DP-G4|+FAULT=73"
  "v10|FAIL:DP-G5|+FAULT=74"
  "v10|FAIL:DP-G11|+FAULT=75"
  "v135x2|FAIL:DP-G6|+FAULT=72"
  "v135x2|FAIL:DP-G4|+FAULT=73"
  "fec4|PASS||$NEEDF"
  "fec2|PASS||$NEEDF"
  "fec4|FAIL:DP-F1|+FAULT=80"
  "fec4|FAIL:DP-F2|+FAULT=81"
  "fec4|FAIL:DP-F3|+FAULT=82"
  "fec4|FAIL:DP-F4|+FAULT=83"
  "fec4|FAIL:DP-F5|+FAULT=84"
  "fec4|FAIL:DP-F6|+FAULT=85"
  "fec4|FAIL:DP-F7|+FAULT=86"
  "fec4|FAIL:DP-F8|+FAULT=87"
  "fec4|FAIL:DP-F11|+FAULT=88"
  "fec4|FAIL:DP-F10|+DP_SINKFAULT=14"
  "fec4|FAIL:DP-F9|+DP_SINKFAULT=15"
  "fec4|FAIL:DP-F9|+DP_SINKFAULT=16"
  "sdpa4|PASS||$NEED,sdp_ok>=6"
  "sdpa2|PASS||$NEED,sdp_ok>=6"
  "sdpa1|PASS||$NEED,sdp_ok>=6"
  "sdpa4|FAIL:DP-S1|+FAULT=28"
  "sdpa4|FAIL:DP-S2|+FAULT=29"
  "sdpa4|FAIL:DP-Q3|+FAULT=115"
  "sdpa4|FAIL:DP-Q3|+FAULT=116"
  "sdpa4|FAIL:DP-Q3|+FAULT=117"
  "sdpa4|FAIL:DP-Q1|+FAULT=118"
  "sdpa4|FAIL:DP-Q2|+FAULT=119"
  "sdpa2|FAIL:DP-S1|+FAULT=28"
  "sdpa2|FAIL:DP-S2|+FAULT=29"
  "sdpa2|FAIL:DP-Q3|+FAULT=115"
  "sdpa2|FAIL:DP-Q3|+FAULT=117"
  "sdpa1|FAIL:DP-S1|+FAULT=28"
  "sdpa1|FAIL:DP-S2|+FAULT=29"
  "sdpa1|FAIL:DP-Q3|+FAULT=115"
  "sdpa1|FAIL:DP-Q3|+FAULT=117"
  "sdpa1|FAIL:DP-Q2|+FAULT=119"
  "mstv|PASS||mst_ok>=2300,acts>=1,aux_bursts>=20,vid1>=3,vid2>=3,ecfs>=3"
  "mstv|FAIL:DP-T12|+FAULT=110"
  "mstv|FAIL:DP-T12|+FAULT=111"
  "mstv|FAIL:DP-T12|+FAULT=112"
  "mstv|FAIL:DP-T13|+FAULT=113"
  "mstv|FAIL:DP-T13|+FAULT=114"
  "lt2|PASS||$NEEDL"
  "lt1|PASS||$NEED,lttpr_hops>=1"
  "lt3r|PASS||$NEED,lttpr_hops>=3"
  "lg2|PASS||$NEEDLG,lttpr_hops>=2"
  "lg1r|PASS||$NEEDLG"
  "lt2|FAIL:DP-R1|+FAULT=100"
  "lt2|FAIL:DP-R2|+FAULT=101"
  "lt2|FAIL:DP-R3|+FAULT=102 +DP_SETTLE=300"
  "lt2|FAIL:DP-R4|+FAULT=105"
  "lt2|FAIL:DP-R5|+FAULT=103"
  "lt2|FAIL:DP-R6|+FAULT=106"
  "lt2|FAIL:DP-R7|+FAULT=104"
  "lt3r|FAIL:DP-R8|+FAULT=107 +DP_SETTLE=50000"
  "lt2|FAIL:DP-R9|+DP_LTTPRFAULT=2"
  "lt2|FAIL:DP-R9|+DP_LTTPRFAULT=3"
  "lt2|FAIL:DP-R10|+DP_LTTPRFAULT=1 +DP_SETTLE=300"
  "lt2|FAIL:DP-A7|+DP_LTTPR_US=900"
  "lg2|FAIL:DP-R4|+FAULT=105"
  "lg2|FAIL:DP-R5|+FAULT=103"
  "lg2|FAIL:DP-R7|+FAULT=104"
  "lg1r|FAIL:DP-R8|+FAULT=107 +DP_SETTLE=50000"
  "fec1|PASS||$NEEDF1"
  "fec1|FAIL:DP-F1|+FAULT=80"
  "fec1|FAIL:DP-F3|+FAULT=82"
  "fec2|FAIL:DP-F1|+FAULT=80"
  "fec2|FAIL:DP-F2|+FAULT=81"
  "g10|FAIL:DP-G3|+FAULT=48"
  "g10|FAIL:DP-G4|+FAULT=49"
  "g10|FAIL:DP-G7|+FAULT=50"
  "g10|FAIL:DP-G8|+FAULT=51"
  "g10|FAIL:DP-G1|+FAULT=52"
  "g10|FAIL:DP-G2|+FAULT=53"
  "g10|FAIL:DP-G5|+FAULT=54"
  "g10|FAIL:DP-G6|+FAULT=55"
  "g10|FAIL:DP-G9|+FAULT=56"
  "g10|FAIL:DP-G10|+FAULT=57"
  "f10x4|PASS||$NEEDR"
  "f10x2|PASS||$NEEDR"
  "f10x1|PASS||$NEEDR"
  "f135x4|PASS||$NEEDR"
  "f135x2|PASS||$NEEDR"
  "f135x1|PASS||$NEEDR"
  "f20x4|PASS||$NEEDR"
  "f20x2|PASS||$NEEDR"
  "f20x1|PASS||$NEEDR"
  "f10i|PASS||$NEEDRI"
  "f20i1|PASS||$NEEDRI"
  "f10x4|FAIL:DP-F12|+FAULT=90"
  "f10x4|FAIL:DP-F12|+FAULT=91"
  "f10x4|FAIL:DP-F13|+FAULT=92"
  "f10x2|FAIL:DP-F12|+FAULT=90"
  "f10x2|FAIL:DP-F12|+FAULT=91"
  "f10x2|FAIL:DP-F13|+FAULT=92"
  "f10x1|FAIL:DP-F12|+FAULT=90"
  "f10x1|FAIL:DP-F12|+FAULT=91"
  "f10x1|FAIL:DP-F13|+FAULT=92"
  "f135x4|FAIL:DP-F12|+FAULT=90"
  "f135x4|FAIL:DP-F12|+FAULT=91"
  "f135x4|FAIL:DP-F13|+FAULT=92"
  "f135x2|FAIL:DP-F12|+FAULT=90"
  "f135x2|FAIL:DP-F12|+FAULT=91"
  "f135x2|FAIL:DP-F13|+FAULT=92"
  "f135x1|FAIL:DP-F12|+FAULT=90"
  "f135x1|FAIL:DP-F12|+FAULT=91"
  "f135x1|FAIL:DP-F13|+FAULT=92"
  "f20x4|FAIL:DP-F12|+FAULT=90"
  "f20x4|FAIL:DP-F12|+FAULT=91"
  "f20x4|FAIL:DP-F13|+FAULT=92"
  "f20x2|FAIL:DP-F12|+FAULT=90"
  "f20x2|FAIL:DP-F12|+FAULT=91"
  "f20x2|FAIL:DP-F13|+FAULT=92"
  "f20x1|FAIL:DP-F12|+FAULT=90"
  "f20x1|FAIL:DP-F12|+FAULT=91"
  "f20x1|FAIL:DP-F13|+FAULT=92"
  "f10i|FAIL:DP-F12|+FAULT=90"
  "f10i|FAIL:DP-F12|+FAULT=91"
  "f10i|FAIL:DP-F13|+FAULT=92"
  "f20i1|FAIL:DP-F12|+FAULT=90"
  "f20i1|FAIL:DP-F12|+FAULT=91"
  "f20i1|FAIL:DP-F13|+FAULT=92"
)

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

# one run: writes "<line>" and the PASS / FAIL line to "$log.res"
do_run() {
  local name=$1 expect=$2 pargs=$3 need=$4 log=$5
  # shellcheck disable=SC2086
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs > "$log" 2>&1
  local rules pass fail dog res
  rules=$(grep -m1 '^DP RULES' "$log" | sed 's/^DP RULES \[[^]]*\] *//')
  pass=$(grep -c '^DP E2E PASS' "$log"); fail=$(grep -c '^DP E2E FAIL' "$log"); dog=$(grep -c 'watchdog\|gave up' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
        res="match"
        local k min v
        for k in $(echo "$need" | tr ',' ' '); do
          min=1
          case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
          v=$(grep -m1 '^DP E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
        done
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  { echo "$name $pargs -> expect $expect: $res"; grep -m2 -E '^DP E2E (PASS|FAIL)' "$log" | sed 's/^/    /'; } > "$log.res"
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/dp/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  logs=()
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    log="$OUT_ROOT/$name.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
    rm -f "$log.res"
    do_run "$name" "$expect" "$pargs" "$need" "$log" &
    logs+=("$log")
    while [ "$(jobs -rp | wc -l)" -ge "$PAR" ]; do wait -n; done
  done
  wait
  for log in "${logs[@]}"; do
    cat "$log.res" | tee -a "$SUMMARY"
    if head -1 "$log.res" | grep -q ': match$'; then n_ok=$((n_ok+1)); else n_bad=$((n_bad+1)); fi
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
