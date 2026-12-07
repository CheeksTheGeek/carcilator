#!/bin/bash
# G3 for one scenario without a simulator: build the b2b harness, run both nodes back to back, compare the lane traces
# with the oracle's golden run.
# Usage: oracle/g3.sh <scenario> [scratch dir]    Env: CARGO_TARGET_DIR (default: a per-scratch-dir one under /mnt/bulk)
set -eu
HERE=$(cd "$(dirname "$0")/.." && pwd)
S=$1
SCR=${2:-/mnt/bulk/carc-scratch-models/g3-$S}
mkdir -p "$SCR"
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/carc-models}
taskset -c ${CPUS:-1-3} cargo build --release -q -j3 --manifest-path "$HERE/Cargo.toml" -p pcievhost-scenarios --bin b2b
[ -d "$SCR/hex" ] || cp -r /root/lab/pcievhost-oracle/verilog/test/hex "$SCR/"
cd "$SCR" && rm -f pvh_trace_*.txt
timeout ${B2B_TIMEOUT:-600} "$CARGO_TARGET_DIR/release/b2b" "$S" --trace . > run.log 2>&1 || echo "b2b exit $?"
tail -1 run.log
grep -a "SCOREBOARD" run.log || true
echo "oracle: $(grep -a 'SCOREBOARD\|finish at' /root/lab/carc-models/oracle/runs/$S/log.txt | tr '\n' ' ')"
python3 -I "$HERE/oracle/compare.py" /root/lab/carc-models/oracle/runs/$S .
