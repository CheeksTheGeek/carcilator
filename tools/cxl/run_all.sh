#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every cxl end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/cxl/run_all.sh [config-name ...]        (default: all configs and all their runs; `sw sw1` = the switch configurations only)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/cxl4/out), JOBS (parallel simulation jobs, default 4, at most 6), RUN_TIMEOUT (per run, default 600 s), SKIP_BUILD=1,
#      SEEDS (a list of seeds; every PASS run of the matrix is repeated for each, default empty), CPUS (default 1-15,17-31).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "CXL E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "CXL E2E FAIL" and the line "CXL RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count; it exits 1 when nothing ran or anything mismatched.
# The switch configurations (`sw`: the Upstream Port's device has 3 Functions, `sw1`: a single function) print their VIOLATION lines and every FAIL run is also judged on them: each must
# carry the simulation time of the clock edge (500 mod 1000 ps), and a rule failure must print one. PASS rows list the feature counters of the new phases (`name>=planned`); the
# PASS line prints `name=done/planned` and the run only passes when every planned operation succeeded. Rows: the Rust model's fault knobs (`+CXL_SW_FAULT=<field>`), the SV
# decode's faults in shadow mode (REF-DIV: the reply differs from what the checker prescribes) and in DUT mode (`+CXL_SW_DUT=1 +FAULT=n`: the checker judges the SV switch).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/cxl4/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
JOBS=${JOBS:-4}
[ "$JOBS" -gt 6 ] && JOBS=6
CPUS=${CPUS:-1-15,17-31}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/cxl4/tmp}
mkdir -p "$OUT_ROOT" "$TMPDIR"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters (testbench parameters; CAPS = Phase 1 advertisement of host and device: IO 2, MEM 4, CACHE 8, 68B/VH 16, LOPT 0x800, PBR 0x40000)
CONFIGS=(
  "m68|-G CAPS=30"
  "s256|-G CAPS=30 -G PCIE_FLIT=1"
  "l256|-G CAPS=2078 -G PCIE_FLIT=1"
  "d68|-G CAPS=30 -G LL68=1 -G WATCH=3000000"
  "io256|-G CAPS=30 -G PCIE_FLIT=1 -G PROGRAMMABLE=1 -G DEVTYPE=2 -G WATCH=3000000"
  "iol256|-G CAPS=2078 -G PCIE_FLIT=1 -G PROGRAMMABLE=1 -G DEVTYPE=2 -G WATCH=3000000"
  "io256t3|-G CAPS=30 -G PCIE_FLIT=1 -G PROGRAMMABLE=1 -G DEVTYPE=3 -G WATCH=3000000"
  "io256t1|-G CAPS=30 -G PCIE_FLIT=1 -G PROGRAMMABLE=1 -G DEVTYPE=1 -G WATCH=3000000"
  "rr68|-G CAPS=30 -G WATCH=3000000"
  "gcmkat|-G NVEC=5250"
  "d68c|-G CAPS=30 -G LL68=1 -G IDE=1 -G WATCH=3000000"
  "d68s|-G CAPS=30 -G LL68=1 -G IDE=2 -G WATCH=3000000"
  "io68c|-G CAPS=30 -G LL68=1 -G IDE=1 -G PROGRAMMABLE=1 -G DEVTYPE=3 -G WATCH=4000000"
  "sw|-G WATCH=2500000"
  "sw1|-G WATCH=2500000 -G NFN=1"
  "io68|-G CAPS=30 -G LL68=1 -G PROGRAMMABLE=1 -G DEVTYPE=3 -G WATCH=4000000"
  "rr256|-G CAPS=30 -G PCIE_FLIT=1 -G WATCH=3000000"
  "rrl256|-G CAPS=2078 -G PCIE_FLIT=1 -G WATCH=3000000"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
RUNS=(
  "m68|PASS||almps_dn>=1,almps_up>=1"
  "s256|PASS||almps_dn>=1,almps_up>=1"
  "l256|PASS||almps_dn>=1,almps_up>=1"
  "m68|FAIL:CXL-FB1|+FAULT=1"
  "m68|FAIL:CXL-AM1|+FAULT=3"
  "m68|PASS|+CXL_HOLD=20000000|almps_dn>=1,almps_up>=1"
  "rr68|PASS|+CXL_PROG=1 +CXL_HOLD=20000000|reads>=48"
  "rr256|PASS|+CXL_PROG=1 +CXL_HOLD=20000000|reads>=48"
  "m68|FAIL:CXL-AM4|+FAULT=2 +CXL_HOLD=20000000"
  "s256|FAIL:CXL-AM4|+FAULT=2 +CXL_HOLD=20000000"
  "rr68|FAIL:CXL-AM4|+CXL_PROG=1 +CXL_FAULT_UP=am_up_first +CXL_HOLD=20000000"
  "rr256|FAIL:CXL-AM4|+CXL_PROG=1 +CXL_FAULT_UP=am_up_first +CXL_HOLD=20000000"
  "rr256|PASS|+CXL_PROG=2 +CXL_DEVTYPE=1|cfg>=30,cache_flows>=3"
  "rr256|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "rr256|FAIL:CXL-DV18|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=cache_on_t3"
  "s256|PASS|+CXL_PROG=3|mem_wr>=13,mem_rd>=18,miss>=5"
  "s256|FAIL:CXL-DV8|+CXL_PROG=3 +FAULT=5"
  "s256|FAIL:CXL-DV11|+CXL_PROG=3 +FAULT=6"
  "s256|FAIL:CXL-CM9|+CXL_PROG=3 +FAULT=7"
  "s256|FAIL:CXL-CM7|+CXL_PROG=3 +FAULT=8"
  "s256|FAIL:CXL-XF3|+CXL_PROG=3 +FAULT=9"
  "s256|FAIL:CXL-XF4|+CXL_PROG=3 +FAULT=10"
  "s256|FAIL:CXL-XF13|+CXL_PROG=3 +FAULT=11"
  "s256|FAIL:CXL-XF14|+CXL_PROG=3 +FAULT=12"
  "s256|FAIL:CXL-FL14|+CXL_PROG=3 +FAULT=13"
  "rr68|PASS|+CXL_PROG=0|almps_dn>=1,almps_up>=1"
  "rr68|PASS|+CXL_PROG=1|reads>=48"
  "rr68|PASS|+CXL_PROG=1 +CXL_CORRUPT_UP=31 +CXL_CORRUPT_DN=33|reads>=48"
  "rr256|PASS|+CXL_PROG=1|reads>=48"
  "d68|PASS|+CXL_PROG=3|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68|PASS|+CXL_PROG=3 +CXL_CORRUPT_UP=40,70 +CXL_CORRUPT_DN=45,80|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68|FAIL:CXL-LL1|+CXL_PROG=3 +FAULT=51"
  "d68|FAIL:CXL-LL3|+CXL_PROG=3 +FAULT=50"
  "d68|FAIL:CXL-LL8|+CXL_PROG=3 +FAULT=52"
  "d68|FAIL:CXL-FL12|+CXL_PROG=3 +FAULT=53"
  "d68|FAIL:CXL-FL14|+CXL_PROG=3 +FAULT=57"
  "d68|FAIL:CXL-RT5|+CXL_PROG=3 +FAULT=54 +CXL_CORRUPT_UP=40"
  "d68|PASS|+CXL_PROG=3 +CXL_VIRAL_UP=3500000 +VIRAL_PS=3500000|mem_wr>=13,mem_rd>=18,miss>=5,viral_peer>=1"
  "d68|FAIL:CXL-VR1|+CXL_PROG=3 +CXL_VIRAL_UP=3500000 +VIRAL_PS=3500000 +FAULT=55"
  "d68|FAIL:CXL-VR2|+CXL_PROG=3 +CXL_VIRAL_UP=3500000 +VIRAL_PS=3500000 +FAULT=56"
  "d68|FAIL:CXL-DV8|+CXL_PROG=3 +FAULT=5"
  "d68|FAIL:CXL-DV11|+CXL_PROG=3 +FAULT=6"
  "d68|FAIL:CXL-CM9|+CXL_PROG=3 +FAULT=7"
  "d68|FAIL:CXL-CM7|+CXL_PROG=3 +FAULT=8"
  "io256|PASS|+CXL_PROG=2 +CXL_DEVTYPE=2|cfg>=30,mmio>=40,mem_wr>=13,mem_rd>=18,miss>=5,mailbox>=1,cache_flows>=3,gpf>=2"
  "io256t1|PASS|+CXL_PROG=2 +CXL_DEVTYPE=1|cfg>=30,cache_flows>=3,gpf>=2"
  "io256|FAIL:CXL-IO1|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=20"
  "io256|FAIL:CXL-IO17|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=21"
  "io256|FAIL:CXL-IO3|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=22"
  "io256|FAIL:CXL-DV1|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=23"
  "io256|FAIL:CXL-DV14|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=24"
  "io256|FAIL:CXL-DV15|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=25"
  "io256|FAIL:CXL-DV16|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=26"
  "io256|FAIL:CXL-DV19|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=27"
  "io256|FAIL:CXL-DV8|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=5"
  "io256|FAIL:CXL-DV11|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=6"
  "io256|FAIL:CXL-CM9|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=7"
  "io256|FAIL:CXL-CM7|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=8"
  "io256|FAIL:CXL-XF3|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=9"
  "io256|FAIL:CXL-XF4|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=10"
  "io256|FAIL:CXL-CA1|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=40"
  "io256|FAIL:CXL-CA2|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=41"
  "io256|FAIL:CXL-CA5|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=42"
  "io256|FAIL:CXL-CA8|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=43"
  "io256|FAIL:CXL-CA13|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=45"
  "io256t3|FAIL:CXL-DV18|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=30"
  "io256|FAIL:CXL-GP1|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=63"
  "io256|FAIL:CXL-GP3|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=61"
  "io256|FAIL:CXL-GP4|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=60"
  "io256|FAIL:CXL-GP5|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=62"
  "io256|FAIL:CXL-GP2|+CXL_PROG=2 +CXL_DEVTYPE=2 +CXL_FAULT_DN=gpf_phase2_early"
  "iol256|FAIL:CXL-GP4|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=60"
  "iol256|PASS|+CXL_PROG=2 +CXL_DEVTYPE=2|cfg>=30,mmio>=40,mem_wr>=13,mem_rd>=18,miss>=5,mailbox>=1,cache_flows>=3"
  "iol256|FAIL:CXL-XF3|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=9"
  "iol256|FAIL:CXL-XF14|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=12"
  "iol256|FAIL:CXL-DV11|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=6"
  "iol256|FAIL:CXL-CA1|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=40"
  "iol256|FAIL:CXL-CA8|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=43"
  "iol256|FAIL:CXL-IO3|+CXL_PROG=2 +CXL_DEVTYPE=2 +FAULT=22"
  "io256t3|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3|cfg>=30,mmio>=40,mem_wr>=13,mem_rd>=18,miss>=5,mailbox>=1,gpf>=2"
  "rr256|PASS|+CXL_PROG=1 +CXL_CORRUPT_UP=21,40 +CXL_CORRUPT_DN=23,50|reads>=48,fec_fixed>=2"
  "rrl256|PASS|+CXL_PROG=1 +CXL_CORRUPT_UP=21,40 +CXL_CORRUPT_DN=23,50|reads>=48,fec_fixed>=2"
  "s256|PASS|+CXL_PROG=3 +CXL_CORRUPT_DN=25,60,90|mem_wr>=13,mem_rd>=18,miss>=5"
  "rr256|FAIL:CXL-XF13|+CXL_PROG=1 +CXL_FAULT_DN=x2_bad_crc"
  "rr256|FAIL:CXL-XF14|+CXL_PROG=1 +CXL_FAULT_UP=x2_bad_fec"
  "rrl256|FAIL:CXL-XF13|+CXL_PROG=1 +CXL_FAULT_UP=x2_bad_crc"
  "rrl256|FAIL:CXL-XF14|+CXL_PROG=1 +CXL_FAULT_DN=x2_bad_fec"
  "rr256|PASS|+CXL_PROG=2|cfg>=30,mmio>=40,mem_wr>=13,mem_rd>=18,miss>=5,cache_flows>=3,mailbox>=1,gpf>=2"
  "rrl256|PASS|+CXL_PROG=1|reads>=48"
  "rrl256|PASS|+CXL_PROG=2|cfg>=30,mmio>=40,mem_wr>=13,mem_rd>=18,miss>=5,cache_flows>=3,mailbox>=1,gpf>=2"
  "rr68|FAIL:CXL-FB1|+CXL_PROG=1 +CXL_FAULT_UP=fb_bad_vendor"
  "rr256|FAIL:CXL-FB1|+CXL_PROG=1 +CXL_FAULT_UP=fb_bad_vendor"
  "rr68|FAIL:CXL-AM5|+CXL_PROG=1 +CXL_FAULT_DN=am_flits_early"
  "rr256|FAIL:CXL-AM5|+CXL_PROG=1 +CXL_FAULT_DN=am_flits_early"
  "rr68|FAIL:CXL-AM13|+CXL_PROG=1 +CXL_FAULT_UP=am_unprompted_status"
  "rr68|FAIL:CXL-FL12|+CXL_PROG=1 +CXL_FAULT_DN=fl_proto_id_half"
  "rr68|PASS|+CXL_PROG=1 +CXL_VIRAL_UP=3500000|reads>=48,viral_peer>=1"
  "rr68|PASS|+CXL_PROG=1 +CXL_VIRAL_DN=3500000|reads>=48"
  "rr68|PASS|+CXL_PROG=1 +CXL_VIRAL_UP=4200000|reads>=48,viral_peer>=1"
  "rr68|FAIL:CXL-VR1|+CXL_PROG=1 +CXL_VIRAL_UP=3500000 +CXL_FAULT_UP=ll_viral_no_crc"
  "rr68|FAIL:CXL-VR2|+CXL_PROG=1 +CXL_VIRAL_UP=3500000 +CXL_FAULT_UP=ll_viral_ack_missing"
  "rr68|FAIL:CXL-VR1|+CXL_PROG=1 +CXL_VIRAL_DN=3500000 +CXL_FAULT_DN=ll_viral_no_crc"
  "rr68|FAIL:CXL-LL1|+CXL_PROG=1 +CXL_FAULT_DN=ll_protocol_before_init"
  "rr68|FAIL:CXL-LL3|+CXL_PROG=1 +CXL_FAULT_DN=ll_init_twice"
  "rr68|FAIL:CXL-LL8|+CXL_PROG=1 +CXL_FAULT_UP=ll_ak_early"
  "rr68|FAIL:CXL-RT5|+CXL_PROG=1 +CXL_FAULT_DN=ll_ack_wrong_eseq +CXL_CORRUPT_DN=12"
  "rr256|FAIL:CXL-XF3|+CXL_PROG=1 +CXL_FAULT_UP=x2_bad_crd"
  "rr256|FAIL:CXL-XF4|+CXL_PROG=1 +CXL_FAULT_DN=x2_empty_with_crd"
  "rrl256|FAIL:CXL-XF3|+CXL_PROG=1 +CXL_FAULT_UP=x2_bad_crd"
  "rr256|FAIL:CXL-IO17|+CXL_PROG=2 +CXL_FAULT_UP=io_locator_wrong_id"
  "rr256|FAIL:CXL-IO1|+CXL_PROG=2 +CXL_FAULT_UP=io_wrong_dvsec_vendor"
  "rr256|FAIL:CXL-IO3|+CXL_PROG=2 +CXL_FAULT_UP=io_hdm_count_zero"
  "rr256|FAIL:CXL-DV1|+CXL_PROG=2 +CXL_FAULT_UP=dv_count_12"
  "rr256|FAIL:CXL-DV8|+CXL_PROG=2 +CXL_FAULT_UP=dv_wrong_dpa"
  "rr256|FAIL:CXL-DV11|+CXL_PROG=2 +CXL_FAULT_UP=dv_miss_zero"
  "rr256|FAIL:CXL-DV14|+CXL_PROG=2 +CXL_FAULT_UP=dv_nxm_clear"
  "rr256|FAIL:CXL-DV15|+CXL_PROG=2 +CXL_FAULT_UP=dv_array_header"
  "rr256|FAIL:CXL-DV16|+CXL_PROG=2 +CXL_FAULT_UP=dv_mailbox_type"
  "rr256|FAIL:CXL-DV19|+CXL_PROG=2 +CXL_FAULT_UP=dv_no_hdm"
  "rr256|FAIL:CXL-CM7|+CXL_PROG=2 +CXL_FAULT_UP=cm_ndr_opcode"
  "rr256|FAIL:CXL-CM9|+CXL_PROG=2 +CXL_FAULT_UP=cm_tag"
  "rr256|FAIL:CXL-CA7|+CXL_PROG=2 +CXL_FAULT_DN=ca_go_state"
  "rr256|FAIL:CXL-GP1|+CXL_PROG=2 +CXL_FAULT_UP=gpf_bad_param"
  "rr256|FAIL:CXL-GP2|+CXL_PROG=2 +CXL_FAULT_DN=gpf_phase2_early"
  "rr256|FAIL:CXL-GP3|+CXL_PROG=2 +CXL_FAULT_UP=gpf_no_rsp2"
  "rr256|FAIL:CXL-GP4|+CXL_PROG=2 +CXL_FAULT_UP=gpf_d2h_after"
  "rr256|FAIL:CXL-GP5|+CXL_PROG=2 +CXL_FAULT_UP=gpf_credit_rtn"
  "rr256|FAIL:CXL-CA10|+CXL_PROG=2 +CXL_FAULT_DN=ca_snoop_twice"
  "rr68|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "io68|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "io68|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_CORRUPT_DN=70,71,72,73,74,75 +CXL_CORRUPT_UP=70,71,72,73,74,75|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "io68|FAIL:CXL-DL1|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=72"
  "io68|FAIL:CXL-DL2|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=70"
  "io68|FAIL:CXL-DL3|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=71"
  "io68|FAIL:CXL-DL4|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=77"
  "io68|FAIL:CXL-DL5|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=75"
  "io68|FAIL:CXL-DL6|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_DN=dll_replay_wrong_order +CXL_CORRUPT_DN=70,71,72,73"
  "io68|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_DN=pipe_mmio +CXL_CORRUPT_UP=46|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "io68|FAIL:CXL-DL6|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_DN=pipe_mmio +CXL_CORRUPT_UP=46 +FAULT=76"
  "io68|FAIL:CXL-DL6|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_DN=pipe_mmio +CXL_CORRUPT_UP=51 +FAULT=76"
  "io68|FAIL:CXL-DL7|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=74 +CXL_CORRUPT_DN=70,71,72,73,74,75"
  "io68|FAIL:CXL-DL8|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=73"
  "io68|FAIL:CXL-DL9|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=78 +CXL_LINGER=40000"
  "io68|FAIL:CXL-DL10|+CXL_PROG=2 +CXL_DEVTYPE=3 +FAULT=79"
  "rr68|FAIL:CXL-DL2|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=dll_bad_lcrc"
  "rr68|FAIL:CXL-DL1|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_DN=dll_bad_frame_crc"
  "rr68|FAIL:CXL-DL3|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_DN=dll_skip_seq"
  "rr68|FAIL:CXL-DL4|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=dll_bad_dllp_crc"
  "rr68|FAIL:CXL-DL5|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=dll_ack_ahead"
  "rr68|FAIL:CXL-DL8|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_DN=dll_no_ack"
  "s256|PASS|+CXL_PROG=3 +CXL_HARD_DN=40,41,42,43 +CXL_HARD_UP=45,46,47,48|mem_wr>=13,mem_rd>=18,miss>=5"
  "l256|PASS|+CXL_PROG=3 +CXL_HARD_DN=40,41,42,43 +CXL_HARD_UP=45,46,47,48|mem_wr>=13,mem_rd>=18,miss>=5"
  "iol256|PASS|+CXL_PROG=2 +CXL_DEVTYPE=2 +CXL_HARD_DN=60,61,62 +CXL_HARD_UP=70,71,72|cfg>=30,cache_flows>=3"
  "rr256|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_HARD_DN=60,61,62 +CXL_HARD_UP=70,71,72|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "rrl256|PASS|+CXL_PROG=1 +CXL_HARD_DN=30,31 +CXL_HARD_UP=35,36|reads>=48"
  "s256|FAIL:CXL-XF15|+CXL_PROG=3 +FAULT=80"
  "s256|FAIL:CXL-XF16|+CXL_PROG=3 +FAULT=81"
  "s256|FAIL:CXL-XF17|+CXL_PROG=3 +FAULT=82 +CXL_HARD_DN=40,41,42,43"
  "s256|FAIL:CXL-XF18|+CXL_PROG=3 +FAULT=83 +CXL_HARD_UP=5,6,7,8"
  "s256|PASS|+CXL_PROG=3 +CXL_FAULT_DN=pipe_mmio +CXL_HARD_UP=36,60|mem_wr>=13,mem_rd>=18,miss>=5"
  "s256|FAIL:CXL-XF18|+CXL_PROG=3 +CXL_FAULT_DN=pipe_mmio +FAULT=83 +CXL_HARD_UP=36"
  "s256|FAIL:CXL-XF18|+CXL_PROG=3 +CXL_FAULT_DN=pipe_mmio +FAULT=83 +CXL_HARD_UP=60"
  "s256|FAIL:CXL-XF19|+CXL_PROG=3 +FAULT=84"
  "rr256|FAIL:CXL-XF15|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=rt2_skip_seq"
  "rr256|FAIL:CXL-XF16|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=rt2_ack_stale"
  "rr256|FAIL:CXL-XF17|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=rt2_no_nak +CXL_HARD_DN=60,61"
  "rr256|FAIL:CXL-XF18|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=rt2_replay_wrong_order +CXL_HARD_UP=5,6,7,8"
  "rr256|FAIL:CXL-XF19|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_FAULT_UP=rt2_no_ack"
  "rr68|PASS|+CXL_PROG=1 +CXL_IDE=contain|reads>=48"
  "rr68|PASS|+CXL_PROG=1 +CXL_IDE=skid|reads>=48"
  "rr68|PASS|+CXL_PROG=1 +CXL_IDE=contain +CXL_IDE_REFRESH=20|reads>=48"
  "rr68|PASS|+CXL_PROG=1 +CXL_IDE=skid +CXL_IDE_REFRESH=20|reads>=48"
  "rr68|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_IDE=contain|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "rr68|FAIL:CXL-ID1|+CXL_PROG=1 +CXL_IDE=contain +CXL_FAULT_UP=ide_bad_mac"
  "rr68|FAIL:CXL-ID1|+CXL_PROG=1 +CXL_IDE=skid +CXL_IDE_REFRESH=20 +CXL_FAULT_UP=ide_bad_mac"
  "rr68|FAIL:CXL-ID2|+CXL_PROG=1 +CXL_IDE=contain +CXL_FAULT_UP=ide_empty_tmac"
  "rr68|FAIL:CXL-ID3|+CXL_PROG=1 +CXL_IDE=contain +CXL_FAULT_UP=ide_late_mac"
  "rr68|FAIL:CXL-ID4|+CXL_PROG=1 +CXL_IDE=contain +CXL_IDE_REFRESH=20 +CXL_FAULT_UP=ide_no_idle"
  "rr68|FAIL:CXL-ID4|+CXL_PROG=1 +CXL_IDE=contain +CXL_IDE_REFRESH=20 +CXL_FAULT_UP=ide_start_mid_epoch"
  "rr68|PASS|+CXL_PROG=1 +CXL_IDE=contain +CXL_CORRUPT_UP=30 +CXL_CORRUPT_DN=33|reads>=48"
  "rr68|PASS|+CXL_PROG=1 +CXL_IDE=skid +CXL_CORRUPT_UP=30,31 +CXL_CORRUPT_DN=12,40,41,42|reads>=48"
  "rr68|PASS|+CXL_PROG=1 +CXL_IDE=contain +CXL_IDE_REFRESH=20 +CXL_CORRUPT_UP=9,20,33,47 +CXL_CORRUPT_DN=11,25,39|reads>=48"
  "rr68|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_IDE=skid +CXL_CORRUPT_UP=40,80 +CXL_CORRUPT_DN=50,90|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "rr68|FAIL:CXL-ID1|+CXL_PROG=1 +CXL_IDE=contain +CXL_CORRUPT_DN=33 +CXL_FAULT_UP=ide_bad_mac"
  "rr68|FAIL:CXL-ID2|+CXL_PROG=1 +CXL_IDE=contain +CXL_CORRUPT_DN=33 +CXL_FAULT_UP=ide_empty_tmac"
  "rr68|FAIL:CXL-ID3|+CXL_PROG=1 +CXL_IDE=contain +CXL_CORRUPT_UP=30 +CXL_FAULT_UP=ide_late_mac"
  "rr68|FAIL:CXL-ID4|+CXL_PROG=1 +CXL_IDE=contain +CXL_IDE_REFRESH=20 +CXL_CORRUPT_DN=33 +CXL_FAULT_UP=ide_no_idle"
  "gcmkat|PASS|+GCMVEC=$HERE/rtl/cxl_ref/nist_gcm96.mem|vectors>=5250,encrypt>=2625,decrypt>=2625,auth_fail>=1"
  "d68c|PASS|+CXL_PROG=3 +CXL_IDE=contain|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68c|PASS|+CXL_PROG=3 +CXL_IDE=contain +CXL_IDE_REFRESH=20 +IDE_REFRESH=20|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68c|PASS|+CXL_PROG=3 +CXL_IDE=contain +CXL_CORRUPT_UP=40,70 +CXL_CORRUPT_DN=45,80|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68c|PASS|+CXL_PROG=3 +CXL_IDE=contain +CXL_IDE_REFRESH=20 +IDE_REFRESH=24 +CXL_CORRUPT_UP=30,60 +CXL_CORRUPT_DN=33,50,51|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68c|FAIL:CXL-ID1|+CXL_PROG=3 +CXL_IDE=contain +FAULT=85"
  "d68c|FAIL:CXL-ID1|+CXL_PROG=3 +CXL_IDE=contain +CXL_CORRUPT_UP=40 +CXL_CORRUPT_DN=45 +FAULT=85"
  "d68c|FAIL:CXL-ID2|+CXL_PROG=3 +CXL_IDE=contain +FAULT=86"
  "d68c|FAIL:CXL-ID3|+CXL_PROG=1 +CXL_IDE=contain +FAULT=87"
  "d68c|FAIL:CXL-ID4|+CXL_PROG=3 +CXL_IDE=contain +CXL_IDE_REFRESH=20 +IDE_REFRESH=20 +FAULT=88"
  "d68c|FAIL:CXL-ID4|+CXL_PROG=3 +CXL_IDE=contain +CXL_IDE_REFRESH=26 +IDE_REFRESH=26 +FAULT=89"
  "d68s|PASS|+CXL_PROG=3 +CXL_IDE=skid|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68s|PASS|+CXL_PROG=3 +CXL_IDE=skid +CXL_IDE_REFRESH=20 +IDE_REFRESH=20|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68s|PASS|+CXL_PROG=3 +CXL_IDE=skid +CXL_CORRUPT_UP=40,70 +CXL_CORRUPT_DN=45,80|mem_wr>=13,mem_rd>=18,miss>=5"
  "d68s|FAIL:CXL-ID1|+CXL_PROG=3 +CXL_IDE=skid +FAULT=85"
  "io68c|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_IDE=contain|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "io68c|PASS|+CXL_PROG=2 +CXL_DEVTYPE=3 +CXL_IDE=contain +CXL_CORRUPT_UP=70,71,72 +CXL_CORRUPT_DN=70,71,72|cfg>=30,mem_wr>=13,mem_rd>=18,mailbox>=1"
  "sw|PASS||enum_ok>=7,cfg_ur>=1,prog>=4,mem_ur>=6,mem_wr>=16,miss>=1,dev0_wr>=8,dev1_wr>=8,acs_ops>=29,acs_ok>=29,direct>=7,redirect>=9,viol>=6,ur>=2,any>=5,io_ur>=9,io_dev>=5,refev>=200,alt_reg>=28,alt_mem>=13,alt_bus>=9,alt_bme>=7,brctl>=7,isa>=8,vga>=14,dsp_bar>=7,iob>=2,dsp_mta>=6,usp_mta>=3,urr>=3,msg>=5,aer>=32,usp_srv>=2,uf_cpl>=1,undef>=5,mfd>=75,served>=4,t1_dev>=5"
  "sw|PASS|+CXL_SW_DUT=1|enum_ok>=7,cfg_ur>=1,prog>=4,mem_ur>=6,mem_wr>=16,miss>=1,dev0_wr>=8,dev1_wr>=8,acs_ops>=29,acs_ok>=29,direct>=7,redirect>=9,viol>=6,ur>=2,any>=5,io_ur>=9,io_dev>=5,refev>=200,alt_reg>=28,alt_mem>=13,alt_bus>=9,alt_bme>=7,brctl>=7,isa>=8,vga>=14,dsp_bar>=7,iob>=2,dsp_mta>=6,usp_mta>=3,urr>=3,msg>=5,aer>=32,usp_srv>=2,uf_cpl>=1,undef>=5,mfd>=75,served>=4,t1_dev>=5"
  "sw1|PASS||enum_ok>=7,cfg_ur>=1,prog>=4,mem_ur>=6,mem_wr>=16,miss>=1,dev0_wr>=8,dev1_wr>=8,acs_ops>=29,acs_ok>=29,direct>=7,redirect>=9,viol>=6,ur>=2,any>=5,io_ur>=9,io_dev>=5,refev>=200,alt_reg>=28,alt_mem>=13,alt_bus>=9,alt_bme>=7,brctl>=7,isa>=8,vga>=14,dsp_bar>=7,iob>=2,dsp_mta>=6,usp_mta>=3,urr>=3,msg>=5,aer>=32,usp_srv>=2,uf_cpl>=1,undef>=4,null_cap>=5,served>=4,t1_dev>=5"
  "sw1|PASS|+CXL_SW_DUT=1|enum_ok>=7,cfg_ur>=1,prog>=4,mem_ur>=6,mem_wr>=16,miss>=1,dev0_wr>=8,dev1_wr>=8,acs_ops>=29,acs_ok>=29,direct>=7,redirect>=9,viol>=6,ur>=2,any>=5,io_ur>=9,io_dev>=5,refev>=200,alt_reg>=28,alt_mem>=13,alt_bus>=9,alt_bme>=7,brctl>=7,isa>=8,vga>=14,dsp_bar>=7,iob>=2,dsp_mta>=6,usp_mta>=3,urr>=3,msg>=5,aer>=32,usp_srv>=2,uf_cpl>=1,undef>=4,null_cap>=5,served>=4,t1_dev>=5"
  "sw|FAIL:CXL-SW1|+CXL_SW_FAULT=wrong_way"
  "sw|FAIL:CXL-SW2|+CXL_SW_FAULT=tag_changed"
  "sw|FAIL:CXL-SW3|+CXL_SW_FAULT=forward_miss"
  "sw|FAIL:CXL-SW4|+CXL_SW_FAULT=cfg_out_of_range"
  "sw|FAIL:CXL-SW5|+CXL_SW_FAULT=mem_wrong_port"
  "sw|FAIL:CXL-SW6|+CXL_SW_FAULT=mem_forward_miss"
  "sw|FAIL:CXL-SW7|+CXL_SW_FAULT=pf_wrong_port"
  "sw|FAIL:CXL-SW7|+CXL_SW_FAULT=pf_limit_exclusive"
  "sw|FAIL:CXL-SW6|+CXL_SW_FAULT=pf_ignore_upper"
  "sw|FAIL:CXL-SW8|+CXL_SW_FAULT=io_wrong_port"
  "sw|FAIL:CXL-SW8|+CXL_SW_FAULT=io_limit_exclusive"
  "sw|FAIL:CXL-SW9|+CXL_SW_FAULT=io_forward_miss"
  "sw|FAIL:CXL-SW9|+CXL_SW_FAULT=io_ignore_iose"
  "sw|FAIL:CXL-SW9|+CXL_SW_FAULT=io16_alias"
  "sw|FAIL:CXL-SW10|+CXL_SW_FAULT=pf_nibble_zero"
  "sw|FAIL:CXL-SW10|+CXL_SW_FAULT=io_up_writable"
  "sw|FAIL:CXL-SW11|+CXL_SW_FAULT=bme_ignored"
  "sw|FAIL:CXL-SW12|+CXL_SW_FAULT=up_misroute"
  "sw|FAIL:CXL-AC1|+CXL_SW_FAULT=sv_ignored"
  "sw|FAIL:CXL-AC1|+CXL_SW_FAULT=sv_limit_exclusive"
  "sw|FAIL:CXL-AC2|+CXL_SW_FAULT=tb_ignored"
  "sw|FAIL:CXL-AC3|+CXL_SW_FAULT=rr_ignored"
  "sw|FAIL:CXL-AC4|+CXL_SW_FAULT=cr_ignored"
  "sw|FAIL:CXL-AC4|+CXL_SW_FAULT=cr_ignores_ro"
  "sw|FAIL:CXL-AC5|+CXL_SW_FAULT=uf_ignored"
  "sw|FAIL:CXL-AC6|+CXL_SW_FAULT=eg_ignored"
  "sw|FAIL:CXL-AC6|+CXL_SW_FAULT=eg_bit_inverted"
  "sw|FAIL:CXL-AC7|+CXL_SW_FAULT=dt_ignored"
  "sw|FAIL:CXL-AC8|+CXL_SW_FAULT=cap_bits_stuck"
  "sw|FAIL:CXL-AC8|+CXL_SW_FAULT=ecv_own_bit_rw"
  "sw|FAIL:CXL-AC9|+CXL_SW_FAULT=viol_no_cpl"
  "sw|FAIL:CXL-AC9|+CXL_SW_FAULT=viol_ur_status"
  "sw|FAIL:CXL-AC9|+CXL_SW_FAULT=viol_no_sta"
  "sw|FAIL:CXL-SW13|+CXL_SW_FAULT=alt_ignore_enable"
  "sw|FAIL:CXL-SW13|+CXL_SW_FAULT=alt_needs_mse"
  "sw|FAIL:CXL-SW13|+CXL_SW_FAULT=alt_wrong_port"
  "sw|FAIL:CXL-SW13|+CXL_SW_FAULT=alt_limit_exclusive"
  "sw|FAIL:CXL-SW14|+CXL_SW_FAULT=alt_bus_ignore_enable"
  "sw|FAIL:CXL-SW14|+CXL_SW_FAULT=alt_bus_exclusive"
  "sw|FAIL:CXL-SW14|+CXL_SW_FAULT=alt_bus_as_type0"
  "sw|FAIL:CXL-SW15|+CXL_SW_FAULT=alt_bme_ignored"
  "sw|FAIL:CXL-SW15|+CXL_SW_FAULT=alt_bme_everywhere"
  "sw|FAIL:CXL-SW16|+CXL_SW_FAULT=alt_ctl_stuck"
  "sw|FAIL:CXL-SW16|+CXL_SW_FAULT=alt_nibble_rw"
  "sw|FAIL:CXL-SW10|+CXL_SW_FAULT=bridge_ctl_stuck"
  "sw|FAIL:CXL-SW5|+CXL_SW_FAULT=dsp_bar_forwards"
  "sw|FAIL:CXL-SW17|+CXL_SW_FAULT=isa_ignored"
  "sw|FAIL:CXL-SW17|+CXL_SW_FAULT=isa_blocks_low"
  "sw|FAIL:CXL-SW17|+CXL_SW_FAULT=isa_up_ignored"
  "sw|FAIL:CXL-SW18|+CXL_SW_FAULT=vga_ignored"
  "sw|FAIL:CXL-SW18|+CXL_SW_FAULT=vga_ignores_mse"
  "sw|FAIL:CXL-SW18|+CXL_SW_FAULT=vga16_ignored"
  "sw|FAIL:CXL-AC10|+CXL_SW_FAULT=iob_ignored"
  "sw|FAIL:CXL-AC11|+CXL_SW_FAULT=dsp_mta_ignored"
  "sw|FAIL:CXL-AC11|+CXL_SW_FAULT=dsp_mta_block_redirects"
  "sw|FAIL:CXL-AC12|+CXL_SW_FAULT=usp_mta_ignored"
  "sw|FAIL:CXL-AC13|+CXL_SW_FAULT=urr_ignored"
  "sw|FAIL:CXL-AC13|+CXL_SW_FAULT=urr_always_ur"
  "sw|FAIL:CXL-AC14|+CXL_SW_FAULT=msg_sv_ignored"
  "sw|FAIL:CXL-AC19|+CXL_SW_FAULT=aer_no_ues"
  "sw|FAIL:CXL-AC19|+CXL_SW_FAULT=aer_np_no_ces"
  "sw|FAIL:CXL-AC19|+CXL_SW_FAULT=aer_ignores_cem"
  "sw|FAIL:CXL-AC20|+CXL_SW_FAULT=aer_logs_masked"
  "sw|FAIL:CXL-AC20|+CXL_SW_FAULT=aer_hdr_overwrite"
  "sw|FAIL:CXL-AC20|+CXL_SW_FAULT=aer_hdr_wrong"
  "sw|FAIL:CXL-AC21|+CXL_SW_FAULT=aer_w1c_ignored"
  "sw|FAIL:CXL-AC21|+CXL_SW_FAULT=aer_mask_stuck"
  "sw|FAIL:CXL-AC15|+CXL_SW_FAULT=mfd_rr_ignored"
  "sw|FAIL:CXL-AC15|+CXL_SW_FAULT=mfd_eg_ignored"
  "sw|FAIL:CXL-AC15|+CXL_SW_FAULT=mfd_dt_ignored"
  "sw|FAIL:CXL-AC15|+CXL_SW_FAULT=mfd_miss_to_fn0"
  "sw|FAIL:CXL-AC16|+CXL_SW_FAULT=mfd_cr_ignored"
  "sw|FAIL:CXL-AC16|+CXL_SW_FAULT=mfd_cr_ignores_ro"
  "sw|FAIL:CXL-AC17|+CXL_SW_FAULT=mfd_sv_implemented"
  "sw|FAIL:CXL-AC17|+CXL_SW_FAULT=mfd_ecv_own_bit_rw"
  "sw|FAIL:CXL-AC9|+CXL_SW_FAULT=mfd_viol_no_cpl"
  "sw|FAIL:CXL-AC9|+CXL_SW_FAULT=mfd_viol_no_sta"
  "sw1|FAIL:CXL-AC18|+CXL_SW_FAULT=usp_acs_present"
  "sw|FAIL:REF-DIV|+FAULT=101"
  "sw|FAIL:REF-DIV|+FAULT=127"
  "sw|FAIL:REF-DIV|+FAULT=109"
  "sw|FAIL:REF-DIV|+FAULT=140"
  "sw|FAIL:REF-DIV|+FAULT=142"
  "sw|FAIL:REF-DIV|+FAULT=150"
  "sw|FAIL:REF-DIV|+FAULT=152"
  "sw|FAIL:REF-DIV|+FAULT=155"
  "sw|FAIL:REF-DIV|+FAULT=161"
  "sw|FAIL:REF-DIV|+FAULT=165"
  "sw|FAIL:REF-DIV|+FAULT=169"
  "sw|FAIL:REF-DIV|+FAULT=172"
  "sw|FAIL:REF-DIV|+FAULT=175"
  "sw|FAIL:REF-DIV|+FAULT=181"
  "sw1|FAIL:REF-DIV|+FAULT=185"
  "sw|FAIL:CXL-SW6|+CXL_SW_DUT=1 +FAULT=99"
  "sw|FAIL:CXL-SW5|+CXL_SW_DUT=1 +FAULT=100"
  "sw|FAIL:CXL-SW7|+CXL_SW_DUT=1 +FAULT=101"
  "sw|FAIL:CXL-SW7|+CXL_SW_DUT=1 +FAULT=102"
  "sw|FAIL:CXL-SW6|+CXL_SW_DUT=1 +FAULT=103"
  "sw|FAIL:CXL-SW8|+CXL_SW_DUT=1 +FAULT=104"
  "sw|FAIL:CXL-SW8|+CXL_SW_DUT=1 +FAULT=105"
  "sw|FAIL:CXL-SW9|+CXL_SW_DUT=1 +FAULT=106"
  "sw|FAIL:CXL-SW9|+CXL_SW_DUT=1 +FAULT=107"
  "sw|FAIL:CXL-SW9|+CXL_SW_DUT=1 +FAULT=108"
  "sw|FAIL:CXL-SW10|+CXL_SW_DUT=1 +FAULT=109"
  "sw|FAIL:CXL-SW10|+CXL_SW_DUT=1 +FAULT=110"
  "sw|FAIL:CXL-SW11|+CXL_SW_DUT=1 +FAULT=111"
  "sw|FAIL:CXL-SW12|+CXL_SW_DUT=1 +FAULT=112"
  "sw|FAIL:CXL-AC1|+CXL_SW_DUT=1 +FAULT=120"
  "sw|FAIL:CXL-AC1|+CXL_SW_DUT=1 +FAULT=121"
  "sw|FAIL:CXL-AC2|+CXL_SW_DUT=1 +FAULT=122"
  "sw|FAIL:CXL-AC3|+CXL_SW_DUT=1 +FAULT=123"
  "sw|FAIL:CXL-AC4|+CXL_SW_DUT=1 +FAULT=124"
  "sw|FAIL:CXL-AC4|+CXL_SW_DUT=1 +FAULT=125"
  "sw|FAIL:CXL-AC5|+CXL_SW_DUT=1 +FAULT=126"
  "sw|FAIL:CXL-AC6|+CXL_SW_DUT=1 +FAULT=127"
  "sw|FAIL:CXL-AC6|+CXL_SW_DUT=1 +FAULT=128"
  "sw|FAIL:CXL-AC7|+CXL_SW_DUT=1 +FAULT=129"
  "sw|FAIL:CXL-AC8|+CXL_SW_DUT=1 +FAULT=130"
  "sw|FAIL:CXL-AC8|+CXL_SW_DUT=1 +FAULT=131"
  "sw|FAIL:CXL-AC9|+CXL_SW_DUT=1 +FAULT=132"
  "sw|FAIL:CXL-AC9|+CXL_SW_DUT=1 +FAULT=133"
  "sw|FAIL:CXL-AC9|+CXL_SW_DUT=1 +FAULT=134"
  "sw|FAIL:CXL-SW13|+CXL_SW_DUT=1 +FAULT=140"
  "sw|FAIL:CXL-SW13|+CXL_SW_DUT=1 +FAULT=141"
  "sw|FAIL:CXL-SW13|+CXL_SW_DUT=1 +FAULT=142"
  "sw|FAIL:CXL-SW13|+CXL_SW_DUT=1 +FAULT=143"
  "sw|FAIL:CXL-SW14|+CXL_SW_DUT=1 +FAULT=144"
  "sw|FAIL:CXL-SW14|+CXL_SW_DUT=1 +FAULT=145"
  "sw|FAIL:CXL-SW14|+CXL_SW_DUT=1 +FAULT=146"
  "sw|FAIL:CXL-SW15|+CXL_SW_DUT=1 +FAULT=147"
  "sw|FAIL:CXL-SW15|+CXL_SW_DUT=1 +FAULT=148"
  "sw|FAIL:CXL-SW16|+CXL_SW_DUT=1 +FAULT=149"
  "sw|FAIL:CXL-SW16|+CXL_SW_DUT=1 +FAULT=150"
  "sw|FAIL:CXL-SW17|+CXL_SW_DUT=1 +FAULT=151"
  "sw|FAIL:CXL-SW17|+CXL_SW_DUT=1 +FAULT=152"
  "sw|FAIL:CXL-SW17|+CXL_SW_DUT=1 +FAULT=153"
  "sw|FAIL:CXL-SW18|+CXL_SW_DUT=1 +FAULT=154"
  "sw|FAIL:CXL-SW18|+CXL_SW_DUT=1 +FAULT=155"
  "sw|FAIL:CXL-SW18|+CXL_SW_DUT=1 +FAULT=156"
  "sw|FAIL:CXL-SW10|+CXL_SW_DUT=1 +FAULT=157"
  "sw|FAIL:CXL-SW5|+CXL_SW_DUT=1 +FAULT=158"
  "sw|FAIL:CXL-AC10|+CXL_SW_DUT=1 +FAULT=160"
  "sw|FAIL:CXL-AC11|+CXL_SW_DUT=1 +FAULT=161"
  "sw|FAIL:CXL-AC11|+CXL_SW_DUT=1 +FAULT=162"
  "sw|FAIL:CXL-AC12|+CXL_SW_DUT=1 +FAULT=163"
  "sw|FAIL:CXL-AC13|+CXL_SW_DUT=1 +FAULT=164"
  "sw|FAIL:CXL-AC13|+CXL_SW_DUT=1 +FAULT=165"
  "sw|FAIL:CXL-AC14|+CXL_SW_DUT=1 +FAULT=166"
  "sw|FAIL:CXL-AC19|+CXL_SW_DUT=1 +FAULT=167"
  "sw|FAIL:CXL-AC19|+CXL_SW_DUT=1 +FAULT=168"
  "sw|FAIL:CXL-AC19|+CXL_SW_DUT=1 +FAULT=169"
  "sw|FAIL:CXL-AC20|+CXL_SW_DUT=1 +FAULT=170"
  "sw|FAIL:CXL-AC20|+CXL_SW_DUT=1 +FAULT=171"
  "sw|FAIL:CXL-AC20|+CXL_SW_DUT=1 +FAULT=172"
  "sw|FAIL:CXL-AC21|+CXL_SW_DUT=1 +FAULT=173"
  "sw|FAIL:CXL-AC21|+CXL_SW_DUT=1 +FAULT=174"
  "sw|FAIL:CXL-AC15|+CXL_SW_DUT=1 +FAULT=175"
  "sw|FAIL:CXL-AC15|+CXL_SW_DUT=1 +FAULT=176"
  "sw|FAIL:CXL-AC15|+CXL_SW_DUT=1 +FAULT=177"
  "sw|FAIL:CXL-AC15|+CXL_SW_DUT=1 +FAULT=178"
  "sw|FAIL:CXL-AC16|+CXL_SW_DUT=1 +FAULT=179"
  "sw|FAIL:CXL-AC16|+CXL_SW_DUT=1 +FAULT=180"
  "sw|FAIL:CXL-AC17|+CXL_SW_DUT=1 +FAULT=181"
  "sw|FAIL:CXL-AC17|+CXL_SW_DUT=1 +FAULT=182"
  "sw|FAIL:CXL-AC9|+CXL_SW_DUT=1 +FAULT=183"
  "sw|FAIL:CXL-AC9|+CXL_SW_DUT=1 +FAULT=184"
  "sw1|FAIL:CXL-AC18|+CXL_SW_DUT=1 +FAULT=185"
)

SEL=("$@")
want() { [ ${#SEL[@]} -eq 0 ] && return 0; local c; for c in "${SEL[@]}"; do [ "$c" = "$1" ] && return 0; done; return 1; }

build() {
  local name=$1 params=$2 args=() p
  for p in $params; do [ "$p" = "-G" ] && continue; args+=(-G "$p"); done
  [ "${SKIP_BUILD:-0}" = 1 ] && return 0
  mkdir -p "$OUT_ROOT/$name"
  rm -rf "$OUT_ROOT/$name/obj"
  local tb=""; case $name in rr*) tb=rr ;; sw*) tb=sw ;; gcmkat*) tb=gcmkat ;; esac
  CXL_TB=$tb CPUS=$CPUS "$HERE/tools/cxl/build.sh" "$name" "$OUT_ROOT/$name" "${args[@]}" > "$OUT_ROOT/$name/build.log" 2>&1 || { echo "BUILD FAIL $name (see $OUT_ROOT/$name/build.log)" | tee -a "$SUMMARY"; return 1; }
}

declare -A BUILT
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; params=${c#*|}
  want "$name" || continue
  if build "$name" "$params"; then BUILT[$name]=1; fi
done

run_one() {
  local idx=$1 name=$2 expect=$3 plus=$4 need=$5 seed=${6:-}
  local log="$OUT_ROOT/$name/run$idx${seed:+.s$seed}.log" res="MISMATCH" detail=""
  # the switch runs print their VIOLATION lines (at most 40): every one of a FAIL run is checked for its time stamp below
  local quiet=+CXL_QUIET
  case $name in sw*) quiet="" ;; esac
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as=8589934592 -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $quiet $plus ${seed:++SEED=$seed} > "$log" 2>&1
  local ids pass
  ids=$(sed -n 's/^CXL RULES \[[^]]*\] *//p' "$log" | tail -1)
  pass=$(grep -c '^CXL E2E PASS' "$log")
  if [ "$expect" = PASS ]; then
    if [ "$pass" -ge 1 ] && [ -z "$ids" ]; then
      res=match
      local line n v
      line=$(grep '^CXL E2E PASS' "$log" | tail -1)
      for n in ${need//,/ }; do
        local k=${n%%>=*} m=${n#*>=}; [ "$m" = "$n" ] && m=1
        v=$(sed -n "s/.* $k=\([0-9]*\).*/\1/p" <<<"$line")
        if [ -z "$v" ] || [ "$v" -lt "$m" ]; then res=MISMATCH; detail="counter $k=${v:-missing} < $m"; fi
      done
    else detail="got: $(grep -m1 '^CXL E2E' "$log") rules=[$ids]"; fi
  else
    local want_ids=${expect#FAIL:}
    want_ids=$(tr ' ' '\n' <<<"$want_ids" | sort | tr '\n' ' ' | sed 's/ $//')
    if grep -q '^CXL E2E FAIL' "$log" && ! grep -q watchdog "$log" && [ "$ids" = "$want_ids" ]; then res=match; else detail="wanted [$want_ids] got [$ids] $(grep -m1 '^CXL E2E' "$log")"; fi
  fi
  if [ "$res" = match ] && [ "$expect" != PASS ]; then
    case $name in
      sw*)
        # the time stamp of every violation is the simulation time of the clock edge the foreign module was evaluated at (posedges of tb_sw.sv: 500 + k * 1000 ps), not a clock count
        # times 1000 (that is 0 mod 1000): a violation line with any other time fails the run; a rule violation must have printed at least one line
        local nv bad_t
        nv=$(grep -c '^CXL VIOLATION' "$log")
        bad_t=$(sed -n 's/^CXL VIOLATION .* t=\([0-9]*\) ps.*/\1/p' "$log" | awk '$1 % 1000 != 500 { print $1; exit }')
        if [ -n "$bad_t" ]; then res=MISMATCH; detail="t=$bad_t not io.time() (clock edges are at 500 mod 1000 ps)"
        elif [ "$nv" -eq 0 ] && [ "$expect" != FAIL:REF-DIV ]; then res=MISMATCH; detail="no VIOLATION line printed for a rule failure"; fi ;;
    esac
  fi
  echo "$res $name run$idx${seed:+ seed=$seed} expect=$expect plus='$plus' $detail" >> "$SUMMARY"
  echo "$res $name run$idx${seed:+ seed=$seed} expect=$expect plus='$plus' $detail"
}

n=0
pids=()
idx=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect plus need <<<"$r"
  idx=$((idx + 1))
  want "$name" || continue
  [ -n "${BUILT[$name]:-}" ] || [ "${SKIP_BUILD:-0}" = 1 ] || continue
  seeds=("")
  [ "$expect" = PASS ] && [ -n "${SEEDS:-}" ] && seeds=("" $SEEDS)
  for s in "${seeds[@]}"; do
    run_one "$idx" "$name" "$expect" "$plus" "$need" "$s" &
    pids+=($!)
    n=$((n + 1))
    while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do sleep 1; done
  done
done
wait
ok=$(grep -c '^match' "$SUMMARY")
bad=$(grep -c '^MISMATCH\|^BUILD FAIL' "$SUMMARY")
echo "runs: $n  match: $ok  mismatch: $bad"
[ "$n" -gt 0 ] && [ "$bad" -eq 0 ] && [ "$ok" -eq "$n" ]
