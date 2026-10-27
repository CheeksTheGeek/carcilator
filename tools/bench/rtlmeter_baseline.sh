#!/bin/bash
# Reference-Verilator baseline over RTLMeter (https://github.com/verilator/rtlmeter), one invocation
# per <DESIGN>:<CONFIG>, serial, pinned to a CPU range, ccache disabled.
# Usage: rtlmeter_baseline.sh CONFIG... (e.g. Servant:serv VeeR-EH1:default); NEXEC env = execute repeats.
# Env: RTLMETER (checkout, venv built with uv), WORK (work root), CPUS (taskset range), TMO (minutes/config).
set -u
RTLMETER=${RTLMETER:-/mnt/bulk/carc-bench/rtlmeter}
WORK=${WORK:-$RTLMETER/work}
CPUS=${CPUS:-0-11}
TMO=${TMO:-120}
NEXEC=${NEXEC:-1}
export LC_ALL=C
export PATH=/mnt/bulk/carc-ref/install/bin:$PATH
export OBJCACHE=            # verilated.mk has "OBJCACHE ?= ccache"; empty env disables ccache
cd "$RTLMETER" || exit 1
mkdir -p "$WORK"
for cfg in "$@"; do
  echo "=== $(date -Is) $cfg load: $(cut -d' ' -f1-3 /proc/loadavg)" | tee -a "$WORK/run.log"
  taskset -c "$CPUS" ./rtlmeter run --workRoot "$WORK" --cases "$cfg:*" --nExecute "$NEXEC" --timeout "$TMO" \
    >> "$WORK/run.log" 2>&1
  echo "--- $cfg rc=$?" >> "$WORK/run.log"
done
