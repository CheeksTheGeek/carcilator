#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the E2E-DDR4 testbench under Carcilator: generate the component shell (gen_shell.py) and the controller's parameter
# include (ddr4_params), then compile rtl/ddr4_ref_ctrl + the shell with crates/ddr4-carc as the foreign device model.
# Usage: tools/ddr4/build.sh <width 4|8|16> <grade e.g. DDR4-2400R> <out dir> [-b <bl mode 0 BL8 | 1 OTF | 2 BC4>] [-d <density Gb>]
#                            [-t <tCK ps>] [-t2 <tCK ps of a second operating point>]
#                            [-R <ranks 1|2|4: ranks of components on the channel, CS_n and ODT per rank>]
#                            [-H <hand-typed timing header, tools/ddr4/hand_DDR4-2400R_x8.svh>] [-G NAME=VAL ...]
#                            [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb [+DDR4_STRICT] [+NTXN=..] ...    (under `timeout`)
# -G sets a testbench parameter at build time (NEG, NTXN, SEED, PD_EVERY, SR_EVERY, RESET_PS, CKE_PS, TDQSCK_PS, SKEW_BASE, FLYBY_PS,
# DQSQ_BASE, DQSQ_STEP, HOT, TRACE). Run time: +TESTMASK=<hex> selects the directed feature tests (rtl/ddr4_ref_ctrl/ddr4_bfm_tests.svh),
# +NEG=<n> selects a deliberate violation.
# Env: CARC (carcilator binary), CARC_SRC (the Carcilator source tree it was built from: its crates/carcilator-rt is the runtime
#      the generated model links, and ddr4-carc must name the same one), CPUS (taskset list, default 1-2), CARCILATOR_TARGET_DIR,
#      DDR4_CARGO_TARGET (cargo target dir of the params tool), TMPDIR, DDR4_SELF_PROFILE=1 (keep Carcilator's self-profile build).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=$1; GRADE=$2; OUT=$3; shift 3
BL=1; DENS=8; TCK=""; TCK2=""; HAND=""; RANKS=1; GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -b) BL=$2; shift 2 ;;
    -d) DENS=$2; shift 2 ;;
    -t) TCK=$2; shift 2 ;;
    -t2) TCK2=$2; shift 2 ;;
    -H) HAND=$2; shift 2 ;;
    -R) RANKS=$2; shift 2 ;;
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
if [ -z "$TCK" ]; then
  case "$GRADE" in
    DDR4-1600*) TCK=1250 ;; DDR4-1866*) TCK=1071 ;; DDR4-2133*) TCK=938 ;; DDR4-2400*) TCK=833 ;;
    DDR4-2666*) TCK=750 ;; DDR4-2933*) TCK=682 ;; DDR4-3200*) TCK=625 ;; *) echo "unknown grade $GRADE"; exit 2 ;;
  esac
fi
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-2}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
export PATH=/root/.cargo/bin:$PATH
export TMPDIR=${TMPDIR:-/mnt/ssd/carc-ia/x1/tmp}
mkdir -p "$TMPDIR" "$OUT"
OUT=$(cd "$OUT" && pwd)
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/ddr4-carc/Cargo.toml.in" > "$HERE/crates/ddr4-carc/Cargo.toml"
# the parameter generator (a plain cargo build of the same crate)
export CARGO_TARGET_DIR=${DDR4_CARGO_TARGET:-/mnt/bulk/carc-target/ddr4carc-cargo}
(cd "$HERE/crates/ddr4-carc" && taskset -c "$CPUS" cargo build --release --bin ddr4_params 2>&1 | tail -3)
"$CARGO_TARGET_DIR/release/ddr4_params" "$W" "$DENS" "$GRADE" "$TCK" "$BL" 0 $TCK2 > "$OUT/ddr4_params.svh"
echo "localparam int P_RANKS = $RANKS;" >> "$OUT/ddr4_params.svh"
if [ -n "$HAND" ]; then python3 -I "$HERE/tools/ddr4/apply_hand.py" "$OUT/ddr4_params.svh" "$HAND" | tee "$OUT/hand.txt"; fi
python3 -I "$HERE/tools/ddr4/gen_shell.py" "$W" "$DENS" "$GRADE" --tck "$TCK" --name ddr4_comp --ranks "$RANKS" --ranks-inc "$OUT/ddr4_ranks.svh" -o "$OUT/shell.sv"
unset CARGO_TARGET_DIR
export CARCILATOR_CODEGEN=native
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/${CARC_TAG:-ddr4carc}-$(basename "$OUT")}
SP=(--no-self-profile)
[ "${DDR4_SELF_PROFILE:-0}" = 1 ] && SP=()
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build "${SP[@]}" -Mdir obj --top-module tb -Wno-fatal -I"$OUT" -I"$HERE/rtl/ddr4_ref_ctrl" "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "$HERE/rtl/ddr4_ref_ctrl/ddr4_phy.sv" "$HERE/rtl/ddr4_ref_ctrl/ddr4_ref_ctrl.sv" "$HERE/rtl/ddr4_ref_ctrl/ddr4_bfm.sv" \
  "$HERE/rtl/ddr4_ref_ctrl/tb_ddr4.sv" \
  --rust-dep ddr4-carc="$HERE/crates/ddr4-carc"
