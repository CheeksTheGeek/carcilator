#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Run one built HMC testbench with plusargs and print the outcome and rule lines (a quick look; run_all.sh judges).
# Usage: tools/hmc/probe.sh <built out dir> <plusarg>...
set -u
D=$1; shift
timeout "${RUN_TIMEOUT:-300}" taskset -c "${CPUS:-2}" prlimit --as=$((8*1024*1024*1024)) -- "$D/obj/Vtb" +HMC_QUIET "$@" > "$D.probe.log" 2>&1
echo "$* => $(grep -h 'E2E' "$D.probe.log" | cut -c1-75) | $(grep -h 'RULES' "$D.probe.log" | sed 's/.*\] //')"
