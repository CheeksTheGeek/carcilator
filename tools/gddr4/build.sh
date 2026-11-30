#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-GDDR4 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter include (gddr4_params),
# then compile rtl/gddr4_ref_ctrl + the shell with crates/gddr4-carc as the foreign device model.
# Usage: tools/gddr4/build.sh <density Mb 256|512|1024> <page KB 2|4> <bin GDDR4-2000|2400|2800|3200> <out dir> [-t <tCK ps>] [-G NAME=VAL ...] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+NEG=<n>] [+NTXN=<n>] [+RDBI=1] [+WDBI=1] [+AC=1] [+PRE=<1-5>] [+WL=<1-7>] ...   (under `timeout`; every mode is a RUN TIME plusarg of
#        the one built model, see rtl/gddr4_ref_ctrl/tb_gddr4.sv)
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime the generated model links, and
#      gddr4-carc must name the same one), CPUS (taskset list), CARCILATOR_TARGET_DIR, GDDR4_CARGO_TARGET (cargo target of the params tool),
#      CARCILATOR_TARGET_PREFIX (default /mnt/bulk/carc-target/gddr4b), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
DENS=$1; PAGE=$2; BIN=$3; OUT=$4; shift 4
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
  case "$BIN" in GDDR4-2000) TCK=1000 ;; GDDR4-2400) TCK=833 ;; GDDR4-2800) TCK=714 ;; GDDR4-3200) TCK=625 ;; *) echo "unknown bin $BIN"; exit 2 ;; esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/gddr4b}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/gddr4-carc/Cargo.toml.in" > "$HERE/crates/gddr4-carc/Cargo.toml"
export CARGO_TARGET_DIR=${GDDR4_CARGO_TARGET:-/mnt/bulk/carc-target/gddr4b-params}
(cd "$HERE/crates/gddr4-carc" && taskset -c "$CPUS" cargo build -j2 --release --bin gddr4_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/gddr4_params" "$DENS" "$PAGE" "$BIN" "$TCK" 0 0 1 2 > "$OUT/gddr4_params.svh"
python3 -I "$HERE/tools/gddr4/gen_shell.py" "$DENS" "$PAGE" "$BIN" --tck "$TCK" -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${CARCILATOR_TARGET_PREFIX:-/mnt/bulk/carc-target/gddr4b}-$(basename "$OUT")}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/gddr4_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/gddr4_ref_ctrl/tb_gddr4.sv" \
  --rust-dep gddr4-carc="$HERE/crates/gddr4-carc"
