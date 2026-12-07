#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every USB Type-C / USB PD end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/usbpd/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usbpd/out), SWEEP_RE (the PASS runs the seed sweep repeats: an extended regular expression on the plusargs), CPUS (default 1-15,17-31), PAR (parallel runs, default 6), RUN_TIMEOUT (per run, default 900 s), SKIP_BUILD=1,
#      SEEDS (a list of seeds for the seed sweep, e.g. "1 2 3"; the sweep runs the PASS runs of the configs with +SEED variation: the partner's seed picks its Type-C timers inside
#      their windows and its policy timers inside theirs).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "USBPD E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "USBPD E2E FAIL" and the line "USBPD RULES [..] <ids>" lists EXACTLY the rule IDs given (comma separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usbpd/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
PAR=${PAR:-6}
SEEDS=${SEEDS:-}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters (ROLE: the DUT, LP_ROLE: the partner; 0 Source, 1 Sink, 2 DRP)
CONFIGS=(
  "s2k|-G ROLE=0 -G LP_ROLE=1"
  "k2s|-G ROLE=1 -G LP_ROLE=0"
  "d2d|-G ROLE=2 -G LP_ROLE=2"
  "s2kf|-G ROLE=0 -G LP_ROLE=1 -G FLIP=1"
  "k2sf|-G ROLE=1 -G LP_ROLE=0 -G FLIP=1 -G PLUG_RA=0"
  "s2d|-G ROLE=0 -G LP_ROLE=2"
  "d2k|-G ROLE=2 -G LP_ROLE=1"
  "d2s|-G ROLE=2 -G LP_ROLE=0"
  "tcpm|"
  "ctvpd|"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
N="contracts"
RUNS=(
  "s2k|PASS|+RUN_MS=1500|$N,frames>=8"
  "s2k|PASS|+SCEN=gsc +RUN_MS=2500|$N,msgs>=6"
  "s2k|PASS|+SCEN=dr +RUN_MS=2500 +EXPECT=3|$N,swapped_dr"
  "s2k|PASS|+SCEN=vc +RUN_MS=2500|$N,msgs>=6"
  "s2k|PASS|+SCEN=soft +RUN_MS=4000 +EXPECT=65|$N,contracts>=1"
  "s2k|PASS|+SCEN=reserved +RUN_MS=2000|$N"
  "s2k|PASS|+SCEN=di +RUN_MS=4000 +EXPECT=3|$N,swapped_dr"
  "s2k|PASS|+SCEN=scext +RUN_MS=2000|$N"
  "s2k|PASS|+SCEN=req +RUN_MS=2500|$N"
  "s2k|PASS|+SCEN=bist +RUN_MS=2500 +EXPECT=129|$N,carrier"
  "s2k|PASS|+SCEN=bistbad +RUN_MS=2000|$N"
  "s2k|PASS|+SCEN=bisttd +RUN_MS=2000|$N"
  "s2k|PASS|+SCEN=hr +RUN_MS=5500 +EXPECT=17|contracts>=2,hard_reset"
  "s2k|PASS|+RACT=1 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=2 +RUN_MS=3500|$N"
  "s2k|PASS|+RACT=3 +RUN_MS=5500 +EXPECT=17|contracts>=2,hard_reset"
  "s2k|PASS|+RACT=4 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=5 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=6 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=7 +RUN_MS=2500|$N"
  "s2k|PASS|+RACT=8 +RUN_MS=2500|$N"
  "k2s|PASS|+RUN_MS=1500|$N,frames>=8"
  "k2s|PASS|+SCEN=gsc +RUN_MS=2500|$N"
  "k2s|PASS|+SCEN=dr +RUN_MS=2500 +EXPECT=3|$N,swapped_dr"
  "k2s|PASS|+SCEN=vc +RUN_MS=2500|$N"
  "k2s|PASS|+SCEN=soft +RUN_MS=4000 +EXPECT=65|$N"
  "k2s|PASS|+SCEN=hr +RUN_MS=5500 +EXPECT=17|contracts>=2,hard_reset"
  "k2s|PASS|+SCEN=epr +RUN_MS=2500|$N"
  "k2s|PASS|+SCEN=reserved +RUN_MS=2000|$N"
  "k2s|PASS|+RACT=1 +RUN_MS=2500|$N"
  "k2s|PASS|+RACT=2 +RUN_MS=3500|$N"
  "k2s|PASS|+RACT=3 +RUN_MS=5500 +EXPECT=17|contracts>=2,hard_reset"
  "k2s|PASS|+RACT=4 +RUN_MS=2500|$N"
  "k2s|PASS|+RACT=5 +RUN_MS=2500|$N"
  "k2s|PASS|+SNKMV=20000 +RUN_MS=1500|$N"
  "d2d|PASS|+RUN_MS=2000|$N"
  "d2d|PASS|+SCEN=dr +RUN_MS=3000 +EXPECT=3|$N"
  "d2d|PASS|+SCEN=prs +RUN_MS=3500|$N"
  "s2kf|PASS|+RUN_MS=1500|$N"
  "k2sf|PASS|+RUN_MS=1500|$N"
  "s2d|PASS|+RUN_MS=2000|$N"
  "d2d|PASS|+UNPLUG_MS=0 +RUN_MS=700 +EXPECT=0|"
  "s2k|PASS|+UNPLUG_MS=1200 +RUN_MS=2200|$N"
  "s2k|PASS|+SCEN=bistbad +LPFAULT=2 +RUN_MS=2000|$N"
  "s2k|PASS|+LPFAULT=2 +RUN_MS=2000|$N"
  "k2s|PASS|+LPFAULT=4 +RUN_MS=2500|$N"
  "k2s|PASS|+LPFAULT=3 +RUN_MS=2500|"
  # the partner sends a PD message (and its retries) before the DUT can be attached (TC Table 4-18): the DUT does not answer and the contract follows as usual
  "s2k|PASS|+LPFAULT=13 +RUN_MS=1500|$N,frames>=8"
  "k2s|PASS|+LPFAULT=13 +RUN_MS=1500|$N,frames>=8"
  "d2k|PASS|+LPFAULT=13 +RUN_MS=1500|$N"
  "d2s|PASS|+LPFAULT=13 +RUN_MS=1500|$N"
  # power role swap (the partner is a DRP that tries to be the Sink: the DUT is the Source first) and Fast Role Swap (the DUT is a DRP, FRS enabled on both ends)
  "d2d|PASS|+SCEN=prs +LPTRY=2 +RUN_MS=2500 +EXPECT=9|$N,swapped_pr,contracts>=2"
  "d2d|PASS|+RACT=10 +LPTRY=2 +RUN_MS=2500 +EXPECT=9|$N,swapped_pr,contracts>=2"
  "d2d|PASS|+SCEN=prs +LPTRY=2 +LPFAULT=7 +RUN_MS=2500 +EXPECT=0|"
  "d2d|PASS|+SCEN=prs +LPTRY=2 +LPFAULT=8 +RUN_MS=2500 +EXPECT=0|"
  "d2d|PASS|+SEED=2 +SCEN=prs +RUN_MS=2500 +EXPECT=9|$N,swapped_pr,contracts>=2"
  "d2d|PASS|+SEED=2 +RACT=10 +RUN_MS=2500 +EXPECT=9|$N,swapped_pr,contracts>=2"
  "d2d|PASS|+SEED=2 +SCEN=prs +LPFAULT=8 +RUN_MS=2500 +EXPECT=0|"
  "d2k|PASS|+RUN_MS=1500|$N"
  "d2k|PASS|+FRS=1 +RACT=11 +RUN_MS=2500 +EXPECT=9|$N,swapped_pr,contracts>=2"
  "d2k|PASS|+FRS=1 +RACT=11 +LPFAULT=9 +RUN_MS=800 +EXPECT=0|"
  "d2s|PASS|+RUN_MS=1500|$N"
  "d2s|PASS|+FRS=1 +SCEN=frs +RUN_MS=2500 +EXPECT=9|$N,swapped_pr,contracts>=2"
  "d2s|PASS|+FRS=1 +SCEN=frs +LPFAULT=7 +RUN_MS=2500 +EXPECT=0|"
  # Data_Reset: the DFP holds VCONN (s2k), the UFP holds VCONN after a VCONN_Swap (k2s vcdr), the DFP does not (s2k)
  "s2k|PASS|+SCEN=dreset +RUN_MS=2500|$N,datareset>=1"
  "s2k|PASS|+RACT=13 +RUN_MS=2500|$N,datareset>=1"
  "s2k|PASS|+RACT=13 +FAULT=78 +RUN_MS=1500 +EXPECT=0|"
  "k2s|PASS|+SCEN=dreset +RUN_MS=2500|$N,datareset>=1"
  "k2s|PASS|+RACT=13 +RUN_MS=2500|$N,datareset>=1"
  "k2s|PASS|+SCEN=vcdr +RUN_MS=3000|$N,datareset>=1"
  "k2s|PASS|+SCEN=dreset +LPFAULT=10 +RUN_MS=1500 +EXPECT=0|"
  # PPS, AVS, EPR keep alive
  "k2s|PASS|+PPS=1 +RUN_MS=1500|$N,pps"
  "k2s|PASS|+PPS=1 +AVS=1 +RUN_MS=1500|$N,avs"
  "k2s|PASS|+PPS=1 +RUN_MS=11500|$N,pps"
  "k2s|PASS|+EPRMODE=1 +RACT=14 +RUN_MS=3000|$N,epr,keepalive>=2"
  "k2s|PASS|+EPRMODE=1 +AVS=1 +RACT=14 +RUN_MS=3000|$N,epr,avs,keepalive>=2"
  "s2k|PASS|+EPRMODE=1 +AVS=1 +SCEN=epr +RUN_MS=3000|$N,epr,avs,keepalive>=2"
  "s2k|PASS|+PPS=1 +RUN_MS=1500|$N,pps"
  "s2k|PASS|+PPS=1 +AVS=1 +RUN_MS=1500|$N,avs"
  "s2k|PASS|+PPS=1 +RUN_MS=11500|$N,pps"
  "s2k|PASS|+PPS=1 +LPFAULT=11 +RUN_MS=15500 +EXPECT=17|contracts>=2,hard_reset"
  "s2k|PASS|+EPRMODE=1 +SCEN=epr +RUN_MS=3000|$N,epr,keepalive>=2"
  "s2k|PASS|+EPRMODE=1 +SCEN=epr +LPFAULT=12 +RUN_MS=3500 +EXPECT=17|hard_reset"
  # Alternate Mode sequences: the DUT as the UFP answers a DFP, the DUT as the DFP runs the sequence (BUSY to the first Enter Mode)
  "k2s|PASS|+SCEN=alt +RUN_MS=2500|$N,altmodes>=1"
  "k2s|PASS|+SCEN=alt +BUSY=1 +RUN_MS=2500|$N,altmodes>=1"
  "k2s|PASS|+SCEN=altsvc +RUN_MS=1500|$N"
  "s2k|PASS|+RACT=15 +RUN_MS=3000|$N,altmodes>=1"
  "s2k|PASS|+RACT=15 +BUSY=1 +RUN_MS=3500|$N,altmodes>=1"
  # the TCPCI model with an RTL TCPM on its I2C side, and the Charge-Through VCONN-Powered USB Device
  "tcpm|PASS|+RUN_MS=1500|contracts"
  "ctvpd|PASS|+RUN_MS=1200|attached,detached,disabled"
  "ctvpd|PASS|+PIN=1 +RUN_MS=1200|attached,detached,disabled"
  "ctvpd|PASS|+VC_MS=500 +RUN_MS=900|attached,disabled"
  # fault runs: the defect of the RTL (+FAULT, usbpd_port.sv) or of the partner, and the rule IDs that have to be reported (exactly these)
  "s2k|FAIL:UPD-C7|+FAULT=1 +RUN_MS=1000 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-C8|+FAULT=2 +RUN_MS=1200 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-C9|+FAULT=3 +UNPLUG_MS=1000 +RUN_MS=2500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-C11|+FAULT=4 +RUN_MS=1000 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-C10|+FAULT=5 +RUN_MS=1000 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-C12|+FAULT=6 +UNPLUG_MS=1000 +RUN_MS=2500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-C2|+FAULT=7 +RUN_MS=1000 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-C5|+FAULT=8 +UNPLUG_MS=0 +RUN_MS=700 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-C4|+FAULT=9 +UNPLUG_MS=0 +RUN_MS=700 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-C6|+FAULT=10 +UNPLUG_MS=0 +RUN_MS=700 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-P7|+FAULT=11 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-P1|+FAULT=13 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-P10|+FAULT=14 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-P12|+FAULT=15 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-L1|+FAULT=16 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-L3|+FAULT=17 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-L5|+FAULT=18 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-L12|+FAULT=19 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-E1|+FAULT=21 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-E2|+FAULT=22 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-E4|+FAULT=23 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-E7|+FAULT=24 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-E5|+FAULT=25 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-E9|+FAULT=26 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-E10|+FAULT=27 +LPFAULT=1 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-L9|+FAULT=28 +RACT=2 +RUN_MS=3500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-E23|+FAULT=29 +SCEN=reserved +RUN_MS=2000 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-E11|+FAULT=31 +SCEN=hr +RUN_MS=5500 +EXPECT=17 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-E12|+FAULT=32 +SCEN=hr +RUN_MS=5500 +EXPECT=17 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-V1|+FAULT=33 +SCEN=di +RUN_MS=4000 +EXPECT=3 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-V3|+FAULT=34 +SCEN=di +RUN_MS=4000 +EXPECT=3 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-B2|+FAULT=35 +SCEN=bistbad +RUN_MS=2000 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-B4|+FAULT=36 +SCEN=bist +RUN_MS=2500 +EXPECT=129 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-L11|+FAULT=37 +LPFAULT=2 +RUN_MS=2000 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-E14|+FAULT=40 +SCEN=dr +RUN_MS=2500 +EXPECT=3 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-E5|+FAULT=41 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E15|+FAULT=50 +SCEN=prs +LPTRY=2 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E16|+FAULT=51 +SCEN=prs +LPTRY=2 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E28|+FAULT=55 +SCEN=prs +LPTRY=2 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E29|+FAULT=56 +SCEN=prs +LPTRY=2 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E31|+FAULT=58 +SCEN=prs +LPTRY=2 +LPFAULT=8 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E14|+FAULT=59 +SCEN=prs +LPTRY=2 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E17|+SEED=2 +FAULT=52 +SCEN=prs +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E18|+SEED=2 +FAULT=53 +SCEN=prs +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E19|+SEED=2 +FAULT=54 +SCEN=prs +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2d|FAIL:UPD-E30|+SEED=2 +FAULT=57 +SCEN=prs +LPFAULT=7 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2k|FAIL:UPD-F1|+FAULT=60 +FRS=1 +RACT=11 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2k|FAIL:UPD-F5|+FAULT=62 +FRS=1 +RACT=11 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2k|FAIL:UPD-F4|+FAULT=63 +FRS=1 +RACT=11 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2k|FAIL:UPD-F8|+FAULT=64 +FRS=1 +RACT=11 +LPFAULT=9 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2s|FAIL:UPD-F2|+FAULT=65 +FRS=1 +SCEN=frs +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2s|FAIL:UPD-F3|+FAULT=66 +FRS=1 +SCEN=frs +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2s|FAIL:UPD-E30|+FAULT=67 +FRS=1 +SCEN=frs +LPFAULT=7 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2s|FAIL:UPD-F7|+FAULT=68 +FRS=1 +SCEN=frs +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2s|FAIL:UPD-F6|+FAULT=69 +FRS=1 +SCEN=frs +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "d2s|FAIL:UPD-F9|+FRS=1 +RACT=12 +RUN_MS=2000 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-D2|+FAULT=70 +RACT=13 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-D3|+FAULT=71 +RACT=13 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-D4|+FAULT=72 +RACT=13 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-D6|+FAULT=74 +RACT=13 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-D6|+FAULT=75 +RACT=13 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-D7|+FAULT=76 +RACT=13 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=40|"
  "s2k|FAIL:UPD-D1|+FAULT=79 +SCEN=dreset +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-D5|+FAULT=73 +SCEN=vcdr +RUN_MS=3000 +EXPECT=0 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-D8|+FAULT=77 +SCEN=dreset +LPFAULT=10 +RUN_MS=2500 +EXPECT=0 +USBPD_SETTLE=40|"
  "k2s|FAIL:UPD-K1|+FAULT=82 +PPS=1 +RUN_MS=12500 +EXPECT=0 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-K3|+FAULT=83 +EPRMODE=1 +RACT=14 +RUN_MS=3000 +EXPECT=0 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-K3|+FAULT=84 +EPRMODE=1 +RACT=14 +RUN_MS=3000 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-K2|+FAULT=81 +PPS=1 +LPFAULT=11 +RUN_MS=18500 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-K4|+FAULT=86 +EPRMODE=1 +SCEN=epr +RUN_MS=3000 +EXPECT=0 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-K5|+FAULT=85 +EPRMODE=1 +SCEN=epr +LPFAULT=12 +RUN_MS=3500 +EXPECT=0 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-C15|+FAULT=96 +LPFAULT=13 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-C15|+FAULT=96 +LPFAULT=13 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "d2k|FAIL:UPD-C15|+FAULT=96 +LPFAULT=13 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-P3|+FAULT=87 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-A1|+FAULT=90 +SCEN=alt +RUN_MS=2500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-A2|+FAULT=91 +SCEN=alt +RUN_MS=2500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-A3|+FAULT=92 +SCEN=alt +RUN_MS=2500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-A5|+FAULT=93 +SCEN=alt +RUN_MS=2500 +USBPD_SETTLE=300|"
  "k2s|FAIL:UPD-A6|+FAULT=95 +SCEN=altsvc +RUN_MS=1500 +USBPD_SETTLE=300|"
  "s2k|FAIL:UPD-A4|+FAULT=94 +RACT=15 +BUSY=1 +RUN_MS=3500 +USBPD_SETTLE=300|"
  "tcpm|FAIL:UPD-T1|+FAULT=100 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "tcpm|FAIL:UPD-T2|+FAULT=101 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "tcpm|FAIL:UPD-T3|+FAULT=102 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "tcpm|FAIL:UPD-T4|+FAULT=103 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "tcpm|FAIL:UPD-T5|+FAULT=104 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "tcpm|FAIL:UPD-T6|+FAULT=105 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "tcpm|FAIL:UPD-T7|+FAULT=106 +RUN_MS=1500 +USBPD_SETTLE=300|"
  "ctvpd|FAIL:UPD-X1|+FAULT=110 +RUN_MS=1200 +USBPD_SETTLE=100|"
  "ctvpd|FAIL:UPD-X2|+FAULT=111 +RUN_MS=1200 +USBPD_SETTLE=100|"
  "ctvpd|FAIL:UPD-X3|+FAULT=112 +RUN_MS=1200 +USBPD_SETTLE=100|"
  "ctvpd|FAIL:UPD-X3|+FAULT=117 +RUN_MS=1200 +USBPD_SETTLE=100|"
  "ctvpd|FAIL:UPD-X4|+FAULT=113 +RUN_MS=1200 +USBPD_SETTLE=100|"
  "ctvpd|FAIL:UPD-X5|+FAULT=114 +RUN_MS=1200 +USBPD_SETTLE=100|"
  "ctvpd|FAIL:UPD-X6|+FAULT=115 +RUN_MS=1200 +USBPD_SETTLE=100|"
  "ctvpd|FAIL:UPD-X6|+FAULT=116 +RUN_MS=1200 +USBPD_SETTLE=100|"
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
  rules=$(grep -m1 '^USBPD RULES' "$log" | sed 's/^USBPD RULES \[[^]]*\] *//')
  pass=$(grep -c '^USBPD E2E PASS' "$log"); fail=$(grep -c '^USBPD E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
        res="match"
        local k min v
        for k in $(echo "$need" | tr ',' ' '); do
          min=1
          case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
          v=$(grep -m1 '^USBPD E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
        done
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  { echo "$name $pargs -> expect $expect: $res"; grep -m2 -E '^USBPD E2E (PASS|FAIL)' "$log" | sed 's/^/    /'; } > "$log.res"
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/usbpd/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  logs=()
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    if [ -n "$SEEDS" ] && [ "$expect" != PASS ]; then continue; fi
    if [ -n "$SEEDS" ] && echo "$pargs" | grep -q "+SEED="; then continue; fi
    if [ -n "$SEEDS" ] && ! echo "$pargs" | grep -qE "${SWEEP_RE:-^\+RUN_MS=1500|SCEN=dr |SCEN=vc |SCEN=soft |SCEN=prs |RACT=10 |RACT=11 |SCEN=frs |SCEN=dreset |RACT=13 \+RUN|SCEN=vcdr|LPFAULT=13 \+RUN_MS=1500|SCEN=alt |SCEN=altsvc|RACT=15 \+RUN|PPS=1( \+AVS=1)? \+RUN_MS=1500|EPRMODE=1 \+(RACT=14|SCEN=epr) \+RUN_MS=3000}"; then continue; fi
    for seed in ${SEEDS:-""}; do
      sa=""; [ -n "$seed" ] && sa="+SEED=$seed"
      log="$OUT_ROOT/$name.$(echo "$pargs $sa" | tr -c 'A-Za-z0-9=\n' '_').log"
      rm -f "$log.res"
      do_run "$name" "$expect" "$pargs $sa" "$need" "$log" &
      logs+=("$log")
      while [ "$(jobs -rp | wc -l)" -ge "$PAR" ]; do wait -n; done
    done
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
