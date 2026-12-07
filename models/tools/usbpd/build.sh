#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one USB Type-C / USB PD end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the reference RTL (rtl/usbpd_ref) and
# crates/usbpd-carc as the foreign-module crate.
# A <name> that starts with `tcpm` builds the TCPCI testbench (tcpm_ref.sv, tb_tcpm.sv, the usbpd_tcpc foreign module), one that starts with `ctvpd` the Charge-Through
# VCONN-Powered USB Device testbench (ctvpd_ref.sv, tb_ctvpd.sv, usbpd_ctvpd), instead of the port testbench.
# Usage: tools/usbpd/build.sh <name> <out dir> [-G PARAM=VAL ...] [-- extra carcilator args]
# Run:   taskset -c 2 timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: USBPD_TARGET_ROOT (parent of the per-testbench Carcilator target dirs, default /mnt/bulk/carc-target; the dir is <USBPD_TARGET_PREFIX, default usbpd-e2e>-<name>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS (default 1-15,17-31), TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
RTL="$HERE/rtl/usbpd_ref"
NAME=$1; OUT=$2; shift 2
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usbpd-carc/Cargo.toml.in" > "$HERE/crates/usbpd-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
KIND=lp; RTLF=("$RTL/usbpd_port.sv" "$RTL/tb_usbpd.sv")
case "$NAME" in tcpm*) KIND=tcpc ;; ctvpd*) KIND=ctvpd ;; esac
[ "$KIND" = tcpc ] && RTLF=("$RTL/tcpm_ref.sv" "$RTL/tb_tcpm.sv")
[ "$KIND" = ctvpd ] && RTLF=("$RTL/ctvpd_ref.sv" "$RTL/tb_ctvpd.sv")
python3 -I "$HERE/tools/usbpd/gen_shell.py" --out "$OUT/shell.sv" --kind "$KIND"
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native CARGO_PROFILE_RELEASE_DEBUG=0
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${USBPD_TARGET_ROOT:-/mnt/bulk/carc-target}/${USBPD_TARGET_PREFIX:-usbpd-e2e}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usbpd}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "$@" \
  "$OUT/shell.sv" "${RTLF[@]}" \
  --rust-dep usbpd-carc="$HERE/crates/usbpd-carc"
