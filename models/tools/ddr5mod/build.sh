#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one ddr5mod Carcilator testbench: generate the foreign-module declarations (tools/ddr5mod/gen_shell.py, and periph's I2C bus
# checker for the SPD5 testbench), compile them with the testbench of rtl/ddr5mod_ref and the foreign-module crates.
# Usage: tools/ddr5mod/build.sh <rcd|db|spd5|sb|ckd|mr|rdimm|cudimm> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c N prlimit --as=8589934592 -- timeout T <out dir>/obj/Vtb +SCRIPT=<file> [+PLUSARGS]
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from), CPUS, TMPDIR,
#      D5M_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; dirs are d5mod-<kind>)
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
KIND=$1; OUT=$2; shift 2
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
case "$KIND" in rcd|db|spd5|sb|ckd|mr|rdimm|cudimm) ;; *) echo "kind must be rcd, db, spd5, sb, ckd, mr, rdimm or cudimm"; exit 2 ;; esac
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr5mod-carc/Cargo.toml.in" > "$HERE/crates/ddr5mod-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/periph-carc/Cargo.toml.in" > "$HERE/crates/periph-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/ddr5mod/gen_shell.py" --out "$OUT/ddr5mod_shell.sv"
SHELLS=("$OUT/ddr5mod_shell.sv")
if [ "$KIND" = spd5 ]; then
  python3 -I "$HERE/tools/periph/gen_shell.py" --proto i2c --out "$OUT/periph_shell.sv"
  SHELLS+=("$OUT/periph_shell.sv")
fi
export PATH=/root/.cargo/bin:$PATH
EXTRA_SRC=(); EXTRA_DEP=(); INC=()
if [ "$KIND" = rdimm ] || [ "$KIND" = cudimm ]; then
  # the module testbenches: x8 16 Gb DDR5-4800 bin B components of crates/ddr5 behind the reference controller; the controller's parameter
  # include carries the link latency of the RCD (rdimm: write adder 1 clock, read adder 1 + K clocks, K = ceil(tPDM / tCK)); a CUDIMM has none
  GRADE=${D5M_GRADE:-4800}
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr5-carc/Cargo.toml.in" > "$HERE/crates/ddr5-carc/Cargo.toml"
  TOOLS_TARGET=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/d5mod}
  (cd "$HERE/crates/ddr5-carc" && CARGO_TARGET_DIR=$TOOLS_TARGET taskset -c "$CPUS" cargo build -j4 --release --bin ddr5_params 2>&1 | tail -2)
  (cd "$HERE" && CARGO_TARGET_DIR=$TOOLS_TARGET taskset -c "$CPUS" cargo build -j4 --release --example d5mtool -p ddr5mod 2>&1 | tail -2)
  TCK=$("$TOOLS_TARGET/release/ddr5_params" 8 16 "$GRADE" B | sed -n 's/.*P_TCK_PS = \([0-9]*\);/\1/p')
  LATW=0; LATR=0
  if [ "$KIND" = rdimm ]; then
    GEN=0; for g in "${GARGS[@]}"; do case "$g" in -GGEN=*) GEN=${g#-GGEN=} ;; esac; done
    DLY=$("$TOOLS_TARGET/release/examples/d5mtool" tpdm "$GEN" "$TCK")
    LATW=1; LATR=$((1 + (DLY + TCK - 1) / TCK))
  fi
  "$TOOLS_TARGET/release/ddr5_params" 8 16 "$GRADE" B $LATW $LATR > "$OUT/ddr5_params.svh"
  ECSCW=$(sed -n 's/.*P_ECS_CW = \([0-9]*\);/\1/p' "$OUT/ddr5_params.svh")
  python3 -I "$HERE/tools/ddr5/gen_shell.py" 8 16 "$GRADE" B --tck "$TCK" --init-div 1000 --ppr-div 1000000 --ecs-cw "$ECSCW" --name ddr5_comp -o "$OUT/ddr5_shell.sv"
  SHELLS+=("$OUT/ddr5_shell.sv")
  EXTRA_SRC=("$HERE/rtl/ddr5mod_ref/mod_sideband.sv" "$HERE/rtl/ddr5_ref_ctrl/ddr5_ctrl.sv")
  [ "$KIND" = rdimm ] && EXTRA_SRC+=("$HERE/rtl/ddr5mod_ref/mod_chan.sv")
  [ "$KIND" = cudimm ] && EXTRA_SRC+=("$HERE/rtl/ddr5mod_ref/mod_chan_cu.sv")
  EXTRA_DEP=(--rust-dep ddr5-carc="$HERE/crates/ddr5-carc")
  INC=(-I"$OUT" -I"$HERE/rtl/ddr5_ref_ctrl")
  unset CARGO_TARGET_DIR
fi
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${D5M_TARGET_ROOT:-/mnt/bulk/carc-target}/d5mod-$KIND}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/d5mod}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${INC[@]}" "${GARGS[@]}" "$@" \
  "${SHELLS[@]}" "$HERE/rtl/ddr5mod_ref/tb_$KIND.sv" "${EXTRA_SRC[@]}" \
  --rust-dep ddr5mod-carc="$HERE/crates/ddr5mod-carc" --rust-dep periph-carc="$HERE/crates/periph-carc" "${EXTRA_DEP[@]}"
