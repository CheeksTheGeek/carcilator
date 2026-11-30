#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-HBM4 testbench under Carcilator: generate the channel shell (gen_shell.py) and the controller's parameter include
# (hbm4_params), then compile rtl/hbm4_ref_ctrl + the shell with crates/hbm4-carc as the foreign device model.
# Usage: tools/hbm4/build.sh <die Gb 24|32> <height 4|8|12|16> <rate Mbps> <out dir> [-s (SPHBM4 shell)] [-t <tCK fs>]
#                            [-T <top file, default tb_hbm4.sv>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+HBM4_STRICT] [+NTXN=..] [+NEG=..] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NTXN, SEED, NEG, PD_EVERY, SR_EVERY, REF_MODE, CAPAR, DBI, WPAR, RPAR, MD, QDLY_FS ...).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the
#      generated model links, and hbm4-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR,
#      HBM4_CARGO_TARGET (cargo target dir of the params tool), HBM4_TARGET_PREFIX (prefix of the per-build Carcilator target dirs), TMPDIR, CARGO_JOBS (default 2).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
DIE=$1; HT=$2; RATE=$3; OUT=$4; shift 4
TCK=""; TOP=tb_hbm4.sv; SP=0; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -t) TCK=$2; shift 2 ;;
    -T) TOP=$2; shift 2 ;;
    -s) SP=1; shift ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
JOBS=${CARGO_JOBS:-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/hbm4}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/hbm4-carc/Cargo.toml.in" > "$HERE/crates/hbm4-carc/Cargo.toml"
export CARGO_TARGET_DIR=${HBM4_CARGO_TARGET:-/mnt/bulk/carc-target/hbm4-cargo}
(cd "$HERE/crates/hbm4-carc" && taskset -c "$CPUS" cargo build -j"$JOBS" --release --bin hbm4_params 2>&1 | tail -3)
if [ -z "$TCK" ]; then TCK=$("$CARGO_TARGET_DIR/release/hbm4_params" "$DIE" "$HT" "$RATE" | sed -n 's/^localparam int P_TCK_FS = \([0-9]*\);/\1/p'); fi
"$CARGO_TARGET_DIR/release/hbm4_params" "$DIE" "$HT" "$RATE" "$TCK" > "$OUT/hbm4_params.svh"
SHELLARGS=()
[ "$SP" = 1 ] && SHELLARGS+=(--sphbm4) && GARGS+=("-DNO_DBI_PINS") && echo "localparam int P_SPHBM4 = 1;" >> "$OUT/hbm4_params.svh"
[ "$SP" = 0 ] && echo "localparam int P_SPHBM4 = 0;" >> "$OUT/hbm4_params.svh"
python3 -I "$HERE/tools/hbm4/gen_shell.py" "$DIE" "$HT" "$RATE" --tck "$TCK" --name hbm4_ch "${SHELLARGS[@]}" -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${HBM4_TARGET_PREFIX:-hbm4}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/hbm4_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/hbm4_ref_ctrl/hbm4_ref_ctrl.sv" "$HERE/rtl/hbm4_ref_ctrl/$TOP" \
  --rust-dep hbm4-carc="$HERE/crates/hbm4-carc"
