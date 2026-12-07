#!/bin/bash
# The shell for every lane count, data width and PCLK mode: (1) port-name check of the generated SystemVerilog against the names the foreign
# crate resolves (tools/pipe/check_ports.py); (2) Carcilator compiles and runs the shell with the MAC side tied to its reset state; the
# PIPE checker inside must report 0 violations.
# Usage: tools/pipe/test_shells.sh <scratch dir> [lanes:width:mode:pclk_mhz ...]
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
CFGS=${*:-"1:8:in:250 4:16:out:125 8:8:in:250 16:32:out:250"}
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-2-3}
python3 -I "$HERE/tools/pipe/check_ports.py"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie-pipe-carc/Cargo.toml.in" > "$HERE/crates/pcie-pipe-carc/Cargo.toml"
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/pcie-pipe-rev-carc/Cargo.toml.in" > "$HERE/crates/pcie-pipe-rev-carc/Cargo.toml"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/pipe/tmp}
mkdir -p "$TMPDIR"
bad=0
for c in $CFGS; do
  IFS=: read -r L W M P <<<"$c"
  D="$S/shell_${L}x${W}_$M"
  mkdir -p "$D"
  python3 -I "$HERE/tools/pipe/gen_shell.py" --lanes "$L" --width "$W" --pclk-mode "$M" --pclk-mhz "$P" --tie-tb "$D/tb.sv" "$D/pipe_phy.sv"
  (cd "$D" && CARCILATOR_TARGET_DIR=${PIPE_SHELL_TARGET_ROOT:-/mnt/bulk/carc-target/pipe-shell}-${L}x${W}-$M taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module shell_tb \
      "$D/pipe_phy.sv" "$D/tb.sv" --rust-dep pcie-pipe-rev-carc="$HERE/crates/pcie-pipe-rev-carc" > build.log 2>&1) || { echo "FAIL  $c: build (see $D/build.log)"; bad=$((bad + 1)); continue; }
  out=$(cd "$D" && taskset -c "${CPUS:-2-3}" timeout 300 ./obj/Vshell_tb 2>&1 | grep 'SHELL TB' || true)
  case "$out" in
    *" 0 checker violation(s)"*) echo "PASS  $c: $out" ;;
    *) echo "FAIL  $c: $out"; bad=$((bad + 1)) ;;
  esac
done
exit $((bad > 0))
