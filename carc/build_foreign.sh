#!/bin/bash
# Build the pcieVhost testbench (verilog/test/test.v of the fork, unchanged) with the Rust pcieVhost as a Carcilator FOREIGN
# module (carc/pcieVHost_foreign.v + crates/pcievhost-carc). Same testbench and run flags as carc/build.sh (the DPI form).
# Usage: carc/build_foreign.sh <out dir> [extra carcilator args...]
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the
#      runtime the generated model links, and pcievhost-carc must name the same one), PVH_V (the fork's verilog dir), CPUS.
set -eu
HERE=$(cd "$(dirname "$0")/.." && pwd)
OUT=$1; shift
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
PVH_V=${PVH_V:-/root/lab/pcievhost-oracle/verilog}
CPUS=${CPUS:-1-3}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcievhost-carc/Cargo.toml.in" > "$HERE/crates/pcievhost-carc/Cargo.toml"
mkdir -p "$OUT"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/carc-models-tbf}
export TMPDIR=${TMPDIR:-/mnt/ssd/carc-ia/x1/tmp}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build -Mdir obj --top-module test \
  +define+VPROC_SV +define+DISP_LINK_WIDE +define+VERILATOR -Wno-WIDTH "$@" \
  +incdir+"$PVH_V/headers" +incdir+"$PVH_V/test" \
  "$PVH_V/lib/Serialiser.v" "$PVH_V/lib/clkmux.v" "$PVH_V/PcieSwDispLink/PcieSwDispLink.v" \
  "$HERE/carc/pcieVHost_foreign.v" "$PVH_V/test/test.v" \
  --rust-dep pcievhost-carc="$HERE/crates/pcievhost-carc"
