#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one nvme testbench with Carcilator: the xdma AXI Bridge shell (tools/xdma/gen_shell.py, built from
# tools/nvme/samples/nvme_bridge.json) with `nvme_carc::Shell` as its foreign module, the AXI adapters (rtl/nvme_ref/axi_adapt.sv) and
# one NVMe user design: the Rust controller model (USER=model) or the SV reference controller (USER=ref, rtl/nvme_ref/nvme_ref.sv).
# Usage: tools/nvme/build.sh <name> <out dir> [--user model|ref] [--msix] [--cmb] [--param NAME=VALUE ...] [-- extra carcilator args]
#   --msix: the bridge advertises an MSI-X capability (table / PBA in BAR 0) and the model keeps the table and sends the messages itself
# Run:   <out dir>/obj/Vtb +PCIE4_HOST=nvme_drv +PCIE4_CHECK [+NVME_FAULT=.. +NVME_MFAULT=.. +NVME_SEED=n +NVME_IRQ +NVME_SCEN=min +NVME_MSIX (with --msix)]
# Env: NVME_TARGET_ROOT (parent of the Carcilator target dirs, default /mnt/bulk/carc-target; the dir is nvme-<name>), CARC, CARC_SRC, CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
USER=model
SAMPLE=nvme_bridge.json
TBX=()
while [ $# -gt 0 ]; do
  case "$1" in
    --user) USER=$2; shift 2 ;;
    --param) TBX+=(--param "$2"); shift 2 ;;
    --cmb) SAMPLE=nvme_bridge_cmb.json; TBX+=(--param CMB_KIB=64 --param PMR_KIB=64); shift ;;
    --msix) SAMPLE=nvme_bridge_msix.json; TBX+=(--msix); shift ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
for c in pcie4-carc xdma-carc nvme-carc; do
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/xdma/gen_shell.py" "$HERE/tools/nvme/samples/$SAMPLE" "$OUT/shell.sv"
sed -i 's|xdma_carc::XdmaCore|nvme_carc::Shell|' "$OUT/shell.sv"
python3 -I "$HERE/tools/nvme/gen_tb.py" --shell "$OUT/shell.sv" --user "$USER" --out "$OUT/tb.sv" "${TBX[@]}" ${TB_ARGS:-}
FILES=("$OUT/shell.sv" "$HERE/rtl/nvme_ref/axi_adapt.sv")
[ "$USER" = ref ] && FILES+=("$HERE/rtl/nvme_ref/nvme_ref.sv")
FILES+=("$OUT/tb.sv")
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native CARGO_PROFILE_RELEASE_DEBUG=0
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${NVME_TARGET_ROOT:-/mnt/bulk/carc-target}/nvme-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/nvme/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "$@" \
  "${FILES[@]}" --rust-dep nvme-carc="$HERE/crates/nvme-carc"
