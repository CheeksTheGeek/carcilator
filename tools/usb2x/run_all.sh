#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every usb2x configuration (USB 2.0 extension protocols) under Carcilator and check the outcome lines.
# Usage: tools/usb2x/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usb2x/out), CPUS (default 1-15,17-31), RUN_TIMEOUT (per run, default 900 s),
#      JOBS (parallel runs, default 8), SKIP_BUILD=1 (use the built models in OUT_ROOT), SEEDS=n (also run the seed sweep, n seeds),
#      USB_TARGET_ROOT, CARC, CARC_SRC (see build.sh).
# One build per CONFIG (a testbench with its mode and tick); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "USB2X E2E PASS" line, no VIOLATION line, and every named counter of the PASS line positive
#   FAIL:<IDS>      "USB2X E2E FAIL" and the line "USB2X RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted):
#                   the injected defect was caught by its own rule and by nothing else; a watchdog line is never a pass of a fault run
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usb2x/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-1-15,17-31}
JOBS=${JOBS:-8}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | MODE | TICK_PS | rtl module | rtl file
CONFIGS=(
  "lpm|1|100000|lpm_dev|lpm_dev.sv"
  "tm|2|100000|tm_dev|tm_dev.sv"
  "ehset|7|125000000|ehset_host|ehset_host.sv"
  "hsic_ns|3|2083|hsic_dev|hsic_dev.sv"
  "hsic_ms|3|1000000|hsic_dev|hsic_dev.sv"
  "bc|5|1000000000|bc_pd|bc_pd.sv"
  "otg|6|100000000|otg_b|otg_b.sv"
  "eusb2|4|20833|eusb2_port|eusb2_port.sv"
  "eusb2hs|8|1042|eusb2_hs|eusb2_hs.sv"
  "otga|12|1000000|otg_a|otg_a.sv"
  "eusb2rep|9|62500|eusb2_rep|eusb2_rep.sv"
  "eusb2l0|10|6944|eusb2_l0|eusb2_l0.sv"
  "eusb2hsw|11|1042|eusb2_hsw|eusb2_hsw.sv"
  "eusb2tp|13|2083|eusb2_tp|eusb2_tp.sv"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated key names; empty: none)
RUNS=(
  "lpm|PASS||entries,exits"
  "lpm|PASS|+LPM_WAKE|entries,exits,dev_exits"
  "lpm|PASS|+LPM_NYET|nyet"
  "lpm|PASS|+LPM_LS=2|"
  "lpm|FAIL:LPM-1|+HFAULT=1|"
  "lpm|FAIL:LPM-2|+HFAULT=2|"
  "lpm|FAIL:LPM-3|+HFAULT=3|"
  "lpm|FAIL:LPM-4|+HFAULT=4|"
  "lpm|FAIL:LPM-5|+HFAULT=5|"
  "lpm|FAIL:LPM-6|+FAULT=7|"
  "lpm|FAIL:LPM-7|+LPM_LS=2 +FAULT=4|"
  "lpm|FAIL:LPM-8|+FAULT=5|"
  "lpm|FAIL:LPM-9|+FAULT=1|"
  "lpm|FAIL:LPM-10|+LPM_NYET +FAULT=6|"
  "lpm|FAIL:LPM-11|+HFAULT=6|"
  "lpm|FAIL:LPM-12|+LPM_WAKE +LPM_NORW +FAULT=2|"
  "lpm|FAIL:LPM-13|+LPM_WAKE +FAULT=3|"
  "lpm|FAIL:LPM-14|+HFAULT=7|"
  "lpm|FAIL:LPM-15|+LPM_WAKE +HFAULT=8|"
  "lpm|FAIL:LPM-16|+LPM_WAKE +HFAULT=9|"
  "lpm|FAIL:LPM-17|+HFAULT=10|"
  "lpm|FAIL:LPM-18|+LPM_WAKE +HFAULT=11|"
  "lpm|FAIL:LPM-19|+HFAULT=12|"
  "lpm|FAIL:LPM-20|+HFAULT=13|"
  "lpm|FAIL:LPM-21|+HFAULT=14|"
  "tm|PASS|+TM_SEL=1|modes"
  "tm|PASS|+TM_SEL=2|modes"
  "tm|PASS|+TM_SEL=3|modes,naks"
  "tm|PASS|+TM_SEL=4|modes,packets"
  "tm|PASS|+TM_SEL=5 +TM_HUB|modes"
  "tm|PASS|+TM_SEL=5|requests"
  "tm|PASS|+TM_SEL=9|requests"
  "tm|PASS|+TM_SEL=6|requests"
  "tm|PASS|+TM_SEL=1 +TM_BUSRESET|modes"
  "tm|PASS|+TM_EHSET|modes"
  "tm|FAIL:TM-1|+TM_SEL=3 +FAULT=2|"
  "tm|FAIL:TM-1|+TM_SEL=3 +FAULT=3|"
  "tm|FAIL:TM-2|+TM_SEL=9 +FAULT=5|"
  "tm|FAIL:TM-2|+TM_SEL=1 +FAULT=10|"
  "tm|FAIL:TM-3|+TM_SEL=5 +FAULT=9|"
  "tm|FAIL:TM-4|+TM_SEL=4 +FAULT=4|"
  "tm|FAIL:TM-5|+TM_SEL=1 +FAULT=1|"
  "tm|FAIL:TM-6|+TM_SEL=1 +TM_BUSRESET +FAULT=6|"
  "tm|FAIL:TM-7|+TM_SEL=4 +FAULT=7|"
  "tm|FAIL:TM-8|+TM_SEL=1 +FAULT=8|"
  "tm|FAIL:TM-13|+TM_EHSET +HFAULT=6|"
  "ehset|PASS|+EH_PID=257|modes"
  "ehset|PASS|+EH_PID=258|modes"
  "ehset|PASS|+EH_PID=259|modes"
  "ehset|PASS|+EH_PID=260|modes"
  "ehset|PASS|+EH_PID=261|"
  "ehset|PASS|+EH_PID=262|steps,sofs"
  "ehset|PASS|+EH_PID=263|steps,sofs"
  "ehset|PASS|+EH_PID=264|steps,sofs"
  "ehset|PASS|+EH_VID=4660|"
  "ehset|FAIL:TM-9|+EH_PID=258 +FAULT=1|"
  "ehset|FAIL:TM-10|+EH_PID=263 +FAULT=2|"
  "ehset|FAIL:TM-11|+EH_PID=262 +FAULT=3|"
  "ehset|FAIL:TM-12|+EH_PID=262 +FAULT=4|"
  "hsic_ns|PASS||connects,packets,replies"
  "hsic_ns|FAIL:HSIC-1|+FAULT=2|"
  "hsic_ns|FAIL:HSIC-2|+FAULT=1|"
  "hsic_ns|FAIL:HSIC-3|+FAULT=3|"
  "hsic_ns|FAIL:HSIC-4|+HFAULT=4|"
  "hsic_ns|FAIL:HSIC-5|+FAULT=6|"
  "hsic_ns|FAIL:HSIC-6|+HFAULT=2|"
  "hsic_ns|FAIL:HSIC-7|+HFAULT=3|"
  "hsic_ns|FAIL:HSIC-8|+HFAULT=1|"
  "hsic_ns|FAIL:HSIC-19|+FAULT=8|"
  "hsic_ns|FAIL:HSIC-19|+HFAULT=18|"
  "hsic_ns|FAIL:HSIC-20|+HFAULT=19|"
  "hsic_ms|PASS||connects,resets,resumes,dev_resumes,suspends,disconnects"
  "hsic_ms|FAIL:HSIC-9|+HFAULT=11|"
  "hsic_ms|FAIL:HSIC-10|+HFAULT=12|"
  "hsic_ms|FAIL:HSIC-11|+FAULT=4|"
  "hsic_ms|FAIL:HSIC-12|+FAULT=5|"
  "hsic_ms|FAIL:HSIC-13|+FAULT=7|"
  "hsic_ms|FAIL:HSIC-14|+HFAULT=17|"
  "hsic_ms|FAIL:HSIC-15|+HFAULT=13|"
  "hsic_ms|FAIL:HSIC-16|+HFAULT=14|"
  "hsic_ms|FAIL:HSIC-17|+HFAULT=15|"
  "hsic_ms|FAIL:HSIC-18|+HFAULT=16|"
  "bc|PASS|+BC_KIND=1|detections,declares,connects"
  "bc|PASS|+BC_KIND=2|detections,declares,connects"
  "bc|PASS|+BC_KIND=3|detections,declares,connects"
  "bc|PASS|+BC_KIND=1 +BC_NOCONTACT|detections,declares,connects"
  "bc|PASS|+BC_KIND=3 +BC_CONTACT_AT=0|detections,declares,connects"
  "bc|PASS|+BC_KIND=3 +BC_RESTART|detections,restarts,connects"
  "bc|PASS|+BC_KIND=2 +BC_RESTART|detections,restarts,connects"
  "bc|FAIL:BC-1|+BC_KIND=1 +FAULT=1|"
  "bc|FAIL:BC-2|+BC_KIND=1 +BC_NOCONTACT +FAULT=2|"
  "bc|FAIL:BC-3|+BC_KIND=1 +FAULT=3|"
  "bc|FAIL:BC-4|+BC_KIND=2 +FAULT=4|"
  "bc|FAIL:BC-5|+BC_KIND=2 +HFAULT=1|"
  "bc|FAIL:BC-6|+BC_KIND=2 +HFAULT=2|"
  "bc|FAIL:BC-7|+BC_KIND=2 +HFAULT=3|"
  "bc|FAIL:BC-8|+BC_KIND=3 +FAULT=5|"
  "bc|FAIL:BC-9|+BC_KIND=3 +FAULT=6|"
  "bc|FAIL:BC-10|+BC_KIND=2 +FAULT=7|"
  "bc|FAIL:BC-11|+BC_KIND=3 +BC_RESTART +FAULT=8|"
  "bc|FAIL:BC-12|+BC_KIND=1 +FAULT=9|"
  "bc|FAIL:USB-C1|+BC_KIND=1 +FAULT=10|"
  "bc|FAIL:USB-C3|+BC_KIND=1 +BC_NOCONTACT +FAULT=12|"
  "bc|FAIL:USB-C4|+BC_KIND=1 +HFAULT=4|"
  "bc|FAIL:USB-C5|+BC_KIND=1 +FAULT=11|"
  "bc|FAIL:USB-C6|+BC_KIND=1 +FAULT=13|"
  "otg|PASS|+OTG_SCEN=1|srp_pulses,hnps"
  "otg|PASS|+OTG_SCEN=2|probes,adp_changes"
  "otg|PASS|+OTG_SCEN=3|probes,adp_changes"
  "otg|PASS|+OTG_SCEN=1 +OTG_NORESP|srp_fails"
  "otg|PASS|+OTG_SCEN=1 +OTG_NOHNP|hnps"
  "otg|PASS|+OTG_SCEN=1 +OTG_NOCONNECT|srp_pulses"
  "otg|PASS|+OTG_SCEN=2 +OTG_SMALL|probes"
  "otg|FAIL:OTG-1|+OTG_SCEN=1 +FAULT=1|"
  "otg|FAIL:OTG-2|+OTG_SCEN=1 +FAULT=2|"
  "otg|FAIL:OTG-3|+OTG_SCEN=1 +OTG_NORESP +FAULT=3|"
  "otg|FAIL:OTG-4|+OTG_SCEN=1 +FAULT=4|"
  "otg|FAIL:OTG-5|+OTG_SCEN=1 +HFAULT=1|"
  "otg|FAIL:OTG-6|+OTG_SCEN=1 +HFAULT=2|"
  "otg|FAIL:OTG-7|+OTG_SCEN=1 +OTG_NOCONNECT +HFAULT=3|"
  "otg|FAIL:OTG-8|+OTG_SCEN=1 +FAULT=5|"
  "otg|FAIL:OTG-8|+OTG_SCEN=1 +FAULT=6|"
  "otg|FAIL:OTG-9|+OTG_SCEN=1 +HFAULT=6|"
  "otg|FAIL:OTG-10|+OTG_SCEN=1 +HFAULT=4|"
  "otg|FAIL:OTG-11|+OTG_SCEN=1 +FAULT=7|"
  "otg|FAIL:OTG-12|+OTG_SCEN=1 +FAULT=8|"
  "otg|FAIL:OTG-13|+OTG_SCEN=1 +HFAULT=5|"
  "otg|FAIL:OTG-14|+OTG_SCEN=1 +OTG_NOHNP +FAULT=9|"
  "otg|FAIL:OTG-15|+OTG_SCEN=2 +FAULT=10|"
  "otg|FAIL:OTG-15|+OTG_SCEN=3 +HFAULT=8|"
  "otg|FAIL:OTG-16|+OTG_SCEN=2 +OTG_SMALL +FAULT=11|"
  "otg|FAIL:OTG-16|+OTG_SCEN=2 +FAULT=12|"
  "otg|FAIL:OTG-16|+OTG_SCEN=3 +HFAULT=10|"
  "otg|FAIL:OTG-17|+OTG_SCEN=2 +HFAULT=9|"
  "otg|FAIL:OTG-18|+OTG_SCEN=3 +HFAULT=7|"
  "otg|FAIL:OTG-19|+OTG_SCEN=1 +HFAULT=11|"
  "otga|PASS|+OTGA_SCEN=1|transitions"
  "otga|PASS|+OTGA_SCEN=2|transitions"
  "otga|PASS|+OTGA_SCEN=3|transitions,b_conns"
  "otga|PASS|+OTGA_SCEN=4 +SEED=1|transitions"
  "otga|PASS|+OTGA_SCEN=5|transitions,b_conns"
  "otga|FAIL:OTG-20|+OTGA_SCEN=3 +FAULT=1|"
  "otga|FAIL:OTG-21|+OTGA_SCEN=1 +FAULT=2|"
  "otga|FAIL:OTG-22|+OTGA_SCEN=1 +FAULT=3|"
  "otga|FAIL:OTG-23|+OTGA_SCEN=1 +FAULT=4|"
  "otga|FAIL:OTG-24|+OTGA_SCEN=1 +FAULT=5|"
  "otga|FAIL:OTG-25|+OTGA_SCEN=3 +FAULT=6|"
  "otga|FAIL:OTG-26|+OTGA_SCEN=3 +FAULT=7|"
  "otga|FAIL:OTG-26|+OTGA_SCEN=3 +FAULT=8|"
  "otga|FAIL:OTG-27|+OTGA_SCEN=1 +FAULT=9|"
  "otga|FAIL:OTG-27|+OTGA_SCEN=1 +FAULT=10|"
  "otga|FAIL:OTG-27|+OTGA_SCEN=1 +FAULT=11|"
  "otga|FAIL:OTG-27|+OTGA_SCEN=1 +FAULT=12|"
  "otga|FAIL:OTG-27|+OTGA_SCEN=3 +FAULT=13|"
  "otga|FAIL:OTG-25|+OTGA_SCEN=3 +FAULT=14|"
  "eusb2rep|PASS|+RSM_SCEN=1|events,transitions"
  "eusb2rep|PASS|+RSM_SCEN=2|events,transitions"
  "eusb2rep|PASS|+RSM_SCEN=3|events,transitions,rows"
  "eusb2rep|PASS|+RSM_SCEN=4|events,transitions"
  "eusb2rep|FAIL:EUSB-30|+RSM_SCEN=3 +FAULT=1|"
  "eusb2rep|FAIL:EUSB-31|+RSM_SCEN=3 +FAULT=2|"
  "eusb2rep|FAIL:EUSB-32|+RSM_SCEN=3 +FAULT=3|"
  "eusb2rep|FAIL:EUSB-33|+RSM_SCEN=3 +FAULT=4|"
  "eusb2rep|FAIL:EUSB-34|+RSM_SCEN=3 +FAULT=5|"
  "eusb2rep|FAIL:EUSB-35|+RSM_SCEN=3 +FAULT=6|"
  "eusb2rep|FAIL:EUSB-36|+RSM_SCEN=1 +FAULT=7|"
  "eusb2rep|FAIL:EUSB-37|+RSM_SCEN=1 +FAULT=8|"
  "eusb2rep|FAIL:EUSB-37|+RSM_SCEN=1 +FAULT=9|"
  "eusb2rep|FAIL:EUSB-37|+RSM_SCEN=1 +FAULT=10|"
  "eusb2rep|FAIL:EUSB-37|+RSM_SCEN=1 +FAULT=11|"
  "eusb2l0|PASS|+L0_SCEN=1|"
  "eusb2l0|PASS|+L0_SCEN=2|"
  "eusb2l0|PASS|+L0_SCEN=3|"
  "eusb2l0|PASS|+L0_SCEN=4|repeater_eops"
  "eusb2l0|PASS|+L0_SCEN=5|bits"
  "eusb2l0|FAIL:EUSB-38|+L0_SCEN=1 +FAULT=1|"
  "eusb2l0|FAIL:EUSB-38|+L0_SCEN=1 +FAULT=2|"
  "eusb2l0|FAIL:EUSB-39|+L0_SCEN=1 +FAULT=3|"
  "eusb2l0|FAIL:EUSB-39|+L0_SCEN=1 +FAULT=4|"
  "eusb2l0|FAIL:EUSB-40|+L0_SCEN=1 +FAULT=5|"
  "eusb2l0|FAIL:EUSB-41|+L0_SCEN=2 +HFAULT=1|"
  "eusb2l0|FAIL:EUSB-42|+L0_SCEN=4 +FAULT=6|"
  "eusb2l0|FAIL:EUSB-42|+L0_SCEN=4 +FAULT=7|"
  "eusb2l0|FAIL:EUSB-43|+L0_SCEN=5 +FAULT=8|"
  "eusb2l0|FAIL:EUSB-44|+L0_SCEN=5 +FAULT=9|"
  "eusb2l0|FAIL:EUSB-44|+L0_SCEN=5 +FAULT=10|"
  "eusb2hsw|PASS||packets,sofs,pings,acks,declares"
  "eusb2hsw|FAIL:EUSB-45|+FAULT=1|"
  "eusb2hsw|FAIL:EUSB-46|+FAULT=2|"
  "eusb2hsw|FAIL:EUSB-46|+FAULT=3|"
  "eusb2hsw|FAIL:EUSB-47|+FAULT=4|"
  "eusb2hsw|FAIL:EUSB-47|+FAULT=5|"
  "eusb2hsw|FAIL:EUSB-47|+FAULT=6|"
  "eusb2hsw|FAIL:EUSB-48|+FAULT=7|"
  "eusb2hsw|FAIL:EUSB-13|+FAULT=8|"
  "eusb2hsw|FAIL:EUSB-15|+HFAULT=1|"
  "eusb2hsw|FAIL:EUSB-46|+HFAULT=2|"
  "eusb2hsw|FAIL:EUSB-49|+HFAULT=3|"
  "eusb2tp|PASS|+V2_TP=0|bursts,reads"
  "eusb2tp|PASS|+V2_TP=1|bursts,reads"
  "eusb2tp|PASS|+V2_TP=2|bursts,reads"
  "eusb2tp|PASS|+V2_TP=3|bursts,reads"
  "eusb2tp|PASS|+V2_TP=4|bursts,reads"
  "eusb2tp|PASS|+V2_TP=5|bursts,reads"
  "eusb2tp|FAIL:EUSB-50|+V2_TP=5 +FAULT=1|"
  "eusb2tp|FAIL:EUSB-50|+V2_TP=5 +FAULT=2|"
  "eusb2tp|FAIL:EUSB-51|+V2_TP=5 +FAULT=3|"
  "eusb2tp|FAIL:EUSB-51|+V2_TP=5 +FAULT=4|"
  "eusb2tp|FAIL:EUSB-52|+V2_TP=5 +FAULT=5|"
  "eusb2tp|FAIL:EUSB-53|+V2_TP=2 +FAULT=6|"
  "eusb2tp|FAIL:EUSB-50|+V2_TP=5 +FAULT=7|"
  "eusb2|PASS|+EU_SCEN=1|cms,raps,configs,wakes,resumes"
  "eusb2|PASS|+EU_SCEN=2|raps,configs,wakes"
  "eusb2hs|PASS|+EU_SCEN=1|packets"
  "eusb2hs|PASS|+EU_SCEN=2|packets"
  "eusb2hs|PASS|+EU_SCEN=3|txns"
  "eusb2hs|PASS|+EU_SCEN=4|"
  "eusb2|FAIL:EUSB-6|+EU_SCEN=1 +FAULT=1|"
  "eusb2|FAIL:EUSB-6|+EU_SCEN=1 +FAULT=2|"
  "eusb2|FAIL:EUSB-6|+EU_SCEN=1 +FAULT=3|"
  "eusb2|FAIL:EUSB-3|+EU_SCEN=1 +FAULT=4|"
  "eusb2|FAIL:EUSB-20|+EU_SCEN=1 +FAULT=5|"
  "eusb2|FAIL:EUSB-22|+EU_SCEN=1 +FAULT=6|"
  "eusb2|FAIL:EUSB-22|+EU_SCEN=1 +FAULT=7|"
  "eusb2|FAIL:EUSB-22|+EU_SCEN=1 +FAULT=8|"
  "eusb2|FAIL:EUSB-14|+EU_SCEN=1 +FAULT=9|"
  "eusb2|FAIL:EUSB-20|+EU_SCEN=1 +FAULT=11|"
  "eusb2|FAIL:EUSB-1|+EU_SCEN=1 +HFAULT=1|"
  "eusb2|FAIL:EUSB-2|+EU_SCEN=1 +HFAULT=2|"
  "eusb2|FAIL:EUSB-3|+EU_SCEN=1 +HFAULT=3|"
  "eusb2|FAIL:EUSB-11|+EU_SCEN=1 +HFAULT=4|"
  "eusb2|FAIL:EUSB-9|+EU_SCEN=1 +HFAULT=5|"
  "eusb2|FAIL:EUSB-12|+EU_SCEN=1 +HFAULT=6|"
  "eusb2|FAIL:EUSB-14|+EU_SCEN=1 +HFAULT=7|"
  "eusb2|FAIL:EUSB-8|+EU_SCEN=1 +HFAULT=8|"
  "eusb2|FAIL:EUSB-7|+EU_SCEN=1 +HFAULT=9|"
  "eusb2|FAIL:EUSB-15|+EU_SCEN=1 +HFAULT=10|"
  "eusb2|FAIL:EUSB-16|+EU_SCEN=2 +HFAULT=11|"
  "eusb2|FAIL:EUSB-21|+EU_SCEN=1 +HFAULT=12|"
  "eusb2|FAIL:EUSB-5|+EU_SCEN=1 +HFAULT=13|"
  "eusb2|FAIL:EUSB-19|+EU_SCEN=2 +HFAULT=14|"
  "eusb2|FAIL:EUSB-4|+EU_SCEN=1 +HFAULT=15|"
  "eusb2|FAIL:EUSB-10|+EU_SCEN=1 +HFAULT=16|"
  "eusb2|FAIL:EUSB-23|+EU_SCEN=1 +HFAULT=17|"
  "eusb2|FAIL:EUSB-13|+EU_SCEN=1 +HFAULT=18|"
  "eusb2hs|FAIL:EUSB-24|+EU_SCEN=1 +FAULT=1|"
  "eusb2hs|FAIL:EUSB-24|+EU_SCEN=1 +FAULT=2|"
  "eusb2hs|FAIL:EUSB-25|+EU_SCEN=1 +FAULT=3|"
  "eusb2hs|FAIL:EUSB-25|+EU_SCEN=1 +FAULT=4|"
  "eusb2hs|FAIL:EUSB-29|+EU_SCEN=2 +FAULT=1|"
  "eusb2hs|FAIL:EUSB-28|+EU_SCEN=2 +FAULT=2|"
  "eusb2hs|FAIL:EUSB-27|+EU_SCEN=2 +FAULT=3|"
  "eusb2hs|FAIL:EUSB-28|+EU_SCEN=2 +FAULT=4|"
  "eusb2hs|FAIL:EUSB-26|+EU_SCEN=3 +FAULT=1|"
  "eusb2hs|FAIL:EUSB-26|+EU_SCEN=3 +FAULT=2|"
  "eusb2hs|FAIL:EUSB-26|+EU_SCEN=3 +FAULT=3|"
  "eusb2hs|FAIL:EUSB-26|+EU_SCEN=3 +FAULT=4|"
  "eusb2hs|FAIL:EUSB-17|+EU_SCEN=4 +HFAULT=1|"
  "eusb2hs|FAIL:EUSB-18|+EU_SCEN=4 +HFAULT=2|"
  "eusb2hs|FAIL:EUSB-18|+EU_SCEN=4 +HFAULT=3|"
  "eusb2hs|FAIL:EUSB-29|+EU_SCEN=4 +HFAULT=5|"
)

# the seed sweep: 20 seeds per configuration vary every timed quantity inside its limits (a gate that cannot fail is no gate:
# crates/usb/tests/*.rs run the same generators against out-of-limit twins)
SEEDS=${SEEDS:-20}
for ((i=1; i<=SEEDS; i++)); do
  RUNS+=("lpm|PASS|+SEED=$i|entries,exits")
  RUNS+=("lpm|PASS|+LPM_WAKE +SEED=$i|entries,exits,dev_exits")
  RUNS+=("tm|PASS|+SEED=$i|requests")
  RUNS+=("ehset|PASS|+SEED=$i|")
  RUNS+=("hsic_ns|PASS|+SEED=$i|connects,packets")
  RUNS+=("bc|PASS|+SEED=$i|detections,declares")
  RUNS+=("otg|PASS|+SEED=$i|")
  RUNS+=("eusb2|PASS|+SEED=$i|raps")
  RUNS+=("eusb2hs|PASS|+SEED=$i|")
  RUNS+=("otga|PASS|+OTGA_SCEN=$(( 1 + i % 5 )) +SEED=$i|transitions")
  RUNS+=("eusb2rep|PASS|+SEED=$i|events")
  RUNS+=("eusb2l0|PASS|+SEED=$i|")
done

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

# one run: prints its two summary lines to a per-run file
run_one() {
  local name=$1 expect=$2 pargs=$3 need=$4 idx=$5
  local log="$OUT_ROOT/$name.$idx.log" res
  # shellcheck disable=SC2086
  taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs > "$log" 2>&1
  local rules pass fail dog
  rules=$(grep -m1 '^USB2X RULES' "$log" | sed 's/^USB2X RULES \[[^]]*\] *//')
  pass=$(grep -c '^USB2X E2E PASS' "$log"); fail=$(grep -c '^USB2X E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
        res="match"
        for k in $(echo "$need" | tr ',' ' '); do
          v=$(grep -m1 '^USB2X E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -le 0 ]; then res="MISMATCH (counter $k='$v', must be > 0)"; break; fi
        done
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  { echo "$name $pargs -> expect $expect: $res"; grep -m2 -E '^USB2X E2E (PASS|FAIL)' "$log" | sed 's/^/    /'; } > "$OUT_ROOT/$name.$idx.res"
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  IFS='|' read -r name mode tick dut rtlf <<< "$c"
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name (MODE=$mode TICK_PS=$tick)" | tee -a "$SUMMARY"
    CPUS=$CPUS "$HERE/tools/usb2x/build.sh" "$name" "$OUT_ROOT/$name" "$dut" "$rtlf" -G "MODE=$mode" -G "TICK_PS=$tick" > "$OUT_ROOT/$name.build.log" 2>&1 \
      || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  idx=0
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    idx=$((idx+1))
    rm -f "$OUT_ROOT/$name.$idx.res"
    run_one "$name" "$expect" "$pargs" "$need" "$idx" &
    while [ "$(jobs -r | wc -l)" -ge "$JOBS" ]; do wait -n; done
  done
  wait
  for ((i=1; i<=idx; i++)); do
    if [ -f "$OUT_ROOT/$name.$i.res" ]; then
      cat "$OUT_ROOT/$name.$i.res" | tee -a "$SUMMARY"
      head -1 "$OUT_ROOT/$name.$i.res" | grep -q ': match$' && n_ok=$((n_ok+1)) || n_bad=$((n_bad+1))
    else
      echo "$name run $i: NO RESULT" | tee -a "$SUMMARY"; n_bad=$((n_bad+1))
    fi
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
