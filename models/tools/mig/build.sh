#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the MIG-shell testbench under Carcilator: generate the port-exact shell (gen_shell.py) and the DDR4 component shell
# (tools/ddr4/gen_shell.py), then compile them with rtl/ddr4_mig and the two foreign-module crates (ddr4-carc: the DRAM device
# model; ddr4-mig-carc: controller, DFI PHY, DFI monitor).
# Usage: tools/mig/build.sh <config> <tb native|axi> <out dir> [-D MACRO ...] [-- extra carcilator args]
#   <config>: mig_x64_native | mig_x72_native (needs -D ECC) | mig_x64_axi | mig_x72_axi | mig_x64_x16part | mig_x64_se
# Run:   <out dir>/obj/Vtb [+DDR4_PATH=fast] [+NTXN=..] [+SEED=..] [+MIG_NEG=n] [+MISUSE=n]     (under `timeout`)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS (taskset list, default 3),
#      CARCILATOR_TARGET_DIR (default /mnt/bulk/carc-target/${CARC_TAG:-dfi}-<out dir name>), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CFG=$1; TB=$2; OUT=$3; shift 3
DEFS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -D) DEFS+=("-D$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/dfi/tmp}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-carc/Cargo.toml.in" > "$HERE/crates/ddr4-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-mig-carc/Cargo.toml.in" > "$HERE/crates/ddr4-mig-carc/Cargo.toml"
python3 -I "$HERE/tools/mig/gen_shell.py" "$CFG" --name ddr4_0 -o "$OUT/ddr4_0.sv"
# the DRAM components of the configuration: x16 parts for mig_x64_x16part, DIMM configurations at 1071 ps (DDR4-1866M), else x8 4 Gb DDR4-2666U
CW=8; CG=DDR4-2666U; CT=750
case "$CFG" in
  mig_x64_x16part) CW=16; DEFS+=(-DX16 -DBGW=1) ;;
  mig_x64_se) DEFS+=(-DSECLK) ;;
  mig_x64_dual|mig_x72_rdimm) CG=DDR4-1866M; CT=1071; DEFS+=(-DDFI_NR=2) ;;   # the DFI bundle's rank width must be known before ddr4_mig_cores.sv is read
  mig_x72_quad) CG=DDR4-1866M; CT=1071; DEFS+=(-DDFI_NR=4) ;;
esac
CD=4; [ "$CFG" = mig_x72_quad ] && CD=16
# the DQ data eye and the per bit board (-D EYEBRD, x8 components; the grade follows -D TCKPS=833 / 625)
EYEOPT=()
for d in "${DEFS[@]}"; do
  case "$d" in
    -DEYEBRD) EYEOPT=(--eye) ;;
    -DTCKPS=833) CG=DDR4-2400R; CT=833 ;;
    -DTCKPS=625) CG=DDR4-3200AA; CT=625 ;;
  esac
done
python3 -I "$HERE/tools/ddr4/gen_shell.py" $CW $CD $CG --tck $CT --name ddr4_comp "${EYEOPT[@]}" -o "$OUT/comp.sv"
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-dfi}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -Wno-MULTIDRIVEN \
  -I"$HERE/rtl/ddr4_mig" "${DEFS[@]}" "$@" \
  "$OUT/comp.sv" "$HERE/rtl/ddr4_mig/ddr4_mig_cores.sv" "$OUT/ddr4_0.sv" "$HERE/rtl/ddr4_mig/tb_mig_$TB.sv" \
  --rust-dep ddr4-carc="$HERE/crates/ddr4-carc" --rust-dep ddr4-mig-carc="$HERE/crates/ddr4-mig-carc"
