#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build a qdma shell testbench with Carcilator: generate the shell (gen_shell.py) and the top-level testbench (gen_tb.py) from an IP
# configuration, then compile them with the reference user design (rtl/qdma_ref) and crates/qdma-carc as the foreign module.
# Usage: tools/qdma/build.sh <config.json|.xci> <out dir> [extra carcilator args...]
# Run:   <out dir>/obj/Vtb +PCIE4_HOST=<program> +PCIE4_CHECK     (under `timeout`; the testbench also has a time limit)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (default 1), CARCILATOR_TARGET_DIR
#      (default $CARCILATOR_TARGET_ROOT or /mnt/bulk/carc-target, then /qdmi-<out dir name>), TMPDIR, TB_ARGS (gen_tb.py args, e.g. --limit-ns 20000000).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CFG=$1; OUT=$2; shift 2
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie4-carc/Cargo.toml.in" > "$HERE/crates/pcie4-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/qdma-carc/Cargo.toml.in" > "$HERE/crates/qdma-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/qdma/gen_shell.py" "$CFG" "$OUT/shell.sv"
python3 -I "$HERE/tools/qdma/gen_tb.py" "$OUT/shell.sv" "$OUT/tb.sv" ${TB_ARGS:-}
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${CARCILATOR_TARGET_ROOT:-/mnt/bulk/carc-target}/qdmi-$(basename "$OUT")}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/qdmi/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb "$@" \
  "$OUT/shell.sv" "$HERE/rtl/qdma_ref/qdma_user.sv" "$HERE/rtl/qdma_ref/qdma_user_byp.sv" "$HERE/rtl/qdma_ref/qdma_user_byp_st.sv" "$OUT/tb.sv" \
  --rust-dep qdma-carc="$HERE/crates/qdma-carc"
