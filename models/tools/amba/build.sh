#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one AMBA end-to-end testbench with Carcilator: generate the shell and testbench (gen_shell.py), compile them with the reference
# RTL (rtl/amba_ref) and crates/amba-carc as the foreign-module crate.
# Usage: tools/amba/build.sh <name> <out dir> <gen_shell.py options...>      (see gen_shell.py --help)
# Run:   <out dir>/obj/Vtb [+AMBA_SEED=n] [+AMBA_TXNS=n]     (under `timeout`)
# Env: AMBA_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target), AMBA_TARGET_PREFIX (target dir
#      name prefix, default amba: the dir is <root>/<prefix>-<name>), CARC (carcilator binary),
#      CARC_SRC (Carcilator source tree the binary was built from: its crates/carcilator-rt is the runtime the generated model links,
#      and amba-carc must name the same one), CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/amba-carc/Cargo.toml.in" > "$HERE/crates/amba-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/amba/gen_shell.py" --out-dir "$OUT" "$@"
RTL="$HERE/rtl/amba_ref"
case " $* " in
  *" bram "*)      FILES="$RTL/axi4_bram.sv" ;;
  *" passthru "*)  FILES="$RTL/amba_slice.sv" ;;
  *" litemodel "*) FILES="" ;;
  *" lite "*)      FILES="$RTL/axil_regs.sv" ;;
  *" apbreg "*)    FILES="$RTL/apb_regs.sv" ;;
  *" ahbsram "*)   FILES="$RTL/ahb_sram.sv" ;;
  *" ahbmodel "*)  FILES="" ;;
  *" ahbapb "*)    FILES="$RTL/ahb2apb.sv $RTL/apb_regs.sv" ;;
  *" ahbapbmodel "*) FILES="$RTL/ahb2apb.sv" ;;
  *" acesys "*)     FILES="$RTL/ace_lite_dma.sv" ;;
  *" acemodel "*)   FILES="" ;;
  *" chisys "*)     FILES="$RTL/chi_rni.sv"; case " $* " in *" --n-rtl-rnf "*) FILES="$FILES $RTL/chi_rnf.sv" ;; esac ;;
  *" stream "*)    FILES="$RTL/amba_slice.sv" ;;
  *) echo "gen_shell.py options must contain --topology bram|passthru|lite|litemodel|stream|apbreg|ahbsram|ahbmodel|ahbapb|ahbapbmodel|acesys|acemodel|chisys"; exit 1 ;;
esac
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native
# one target dir per testbench: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${AMBA_TARGET_ROOT:-/mnt/bulk/carc-target}/${AMBA_TARGET_PREFIX:-amba}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/ssd/carc-ia/x1/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-MULTIDRIVEN -Wno-UNSIGNED \
  "$OUT/shell.sv" $FILES "$OUT/tb.sv" \
  --rust-dep amba-carc="$HERE/crates/amba-carc"
