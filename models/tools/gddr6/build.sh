#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-GDDR6 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include (gddr6_params),
# then compile rtl/gddr6_ref_ctrl + the shell with crates/gddr6-carc as the foreign device model.
# Usage: tools/gddr6/build.sh <density Gb 8|12|16|24|32> <grade G12..G20> <out dir> [-t <tCK ps>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NTXN=<n>] [+X8=1] [+PC=1] [+QDR=1] [+GDDR6_STRICT]     (under `timeout`; the modes and negatives are run time
#        plusargs of the one built model: +X8=1 clamshell straps, +PC=1 pseudo-channel strap, +QDR=1 WCK QDR; see rtl/gddr6_ref_ctrl/tb_gddr6.sv)
# -G sets a testbench parameter at build time (NTXN, SEED, NEG, MAXCYC).
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated model
#      links, and gddr6-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, GDDR6_CARGO_TARGET (cargo target of the params tool), CARCILATOR_TARGET_PREFIX (target dir prefix, default /mnt/bulk/carc-target/gd6), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
DENS=$1; GRADE=$2; OUT=$3; shift 3
TCK=""; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -t) TCK=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$GRADE" in G12) TCK=664 ;; G14) TCK=568 ;; G16) TCK=496 ;; G18) TCK=440 ;; G20) TCK=400 ;; *) echo "unknown grade $GRADE"; exit 2 ;; esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/gd6}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/gddr6-carc/Cargo.toml.in" > "$HERE/crates/gddr6-carc/Cargo.toml"
export CARGO_TARGET_DIR=${GDDR6_CARGO_TARGET:-/mnt/bulk/carc-target/gd6}
(cd "$HERE/crates/gddr6-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin gddr6_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/gddr6_params" "$DENS" "$GRADE" "$TCK" > "$OUT/gddr6_params.svh"
python3 -I "$HERE/tools/gddr6/gen_shell.py" "$DENS" "$GRADE" --tck "$TCK" -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${CARCILATOR_TARGET_PREFIX:-/mnt/bulk/carc-target/gd6}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/gddr6_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/gddr6_ref_ctrl/tb_gddr6.sv" \
  --rust-dep gddr6-carc="$HERE/crates/gddr6-carc"
