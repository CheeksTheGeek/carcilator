#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one usbclass end-to-end testbench with Carcilator: generate the foreign-module declaration (gen_shell.py), compile it with the
# RTL of the configuration and crates/usbclass-carc as the foreign-module crate.
# Usage: tools/usbclass/build.sh <config> <out dir> [-G PARAM=VAL ...]
#   configs: ref_*     the SV reference class devices (rtl/usbclass_ref; -G FUNC=1 MSC, 2 HID, 3 NCM, 4 UVC iso, 5 UAC2, 6 UVC bulk)
#            oss_cdc   the open-source ultraembedded core_usb_cdc (CDC-ACM, pinned commit, cloned by tools/usbclass/oss_fetch.sh)
#            oss_uvc   yang151-bit/usb2.0-HS-uvc, a high-speed UVC camera device on UTMI (pinned commit, cloned by oss_fetch.sh)
#            ref       the SV reference class device rtl/usbclass_ref/usbclass_dev.sv (FUNC parameter selects the class function)
# Run:   taskset -c <cpus> timeout N <out dir>/obj/Vtb [+PLUSARGS]
# Env: UC_TARGET_ROOT (parent of the per-config Carcilator target dirs, default /mnt/bulk/carc-target; the dir is usbclass-<config>),
#      CARC (carcilator binary), CARC_SRC (Carcilator source tree the binary was built from), CPUS, TMPDIR, OSS (clone root).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
GARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    -G) GARGS+=("-G$2"); shift 2 ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
OSS=${OSS:-/mnt/bulk/carc-scratch-models/oss}
OSS_CDC_SHA=d61b43fbd97fcb333fde203d7b885da315e3c2d4
OSS_UVC_SHA=22e231f4c12cecfe6bb2eb7ceef94a148070ee06
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/usbclass-carc/Cargo.toml.in" > "$HERE/crates/usbclass-carc/Cargo.toml"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/usbclass/gen_shell.py" --out "$OUT/shell.sv"
RTL="$HERE/rtl/usbclass_ref"
FILES=()
INCS=()
case "$NAME" in
  oss_cdc*)
    D="$OSS/core_usb_cdc"
    [ "$(git -C "$D" rev-parse HEAD 2>/dev/null)" = "$OSS_CDC_SHA" ] || { echo "$D is not at $OSS_CDC_SHA: run tools/usbclass/oss_fetch.sh"; exit 1; }
    INCS=("-I$D/src_v")
    FILES=("$D/src_v/usbf_crc16.v" "$D/src_v/usbf_sie_rx.v" "$D/src_v/usbf_sie_tx.v" "$D/src_v/usbf_device_core.v" "$D/src_v/usb_desc_rom.v" "$D/src_v/usb_cdc_core.v" "$RTL/tb_oss_cdc.sv")
    ;;
  oss_uvc*)
    D="$OSS/usb2_hs_uvc"
    [ "$(git -C "$D" rev-parse HEAD 2>/dev/null)" = "$OSS_UVC_SHA" ] || { echo "$D is not at $OSS_UVC_SHA: run tools/usbclass/oss_fetch.sh"; exit 1; }
    INCS=("-I$D")
    # the core and its descriptor ROM; top.v, usb_uvc_top.v, usb_wrapper.v and frame.v use Gowin vendor IP (PLL, FIFO) and are not compiled
    # the descriptor ROM uses a bit-select of an unsized macro in a concatenation (not LRM): a patched copy goes to the output directory
    python3 -I "$HERE/tools/usbclass/patch_uvc_desc.py" "$D" "$OUT/usb_descriptor_video.v"
    FILES=("$D/usbf_crc16.v" "$D/usbf_sie_rx.v" "$D/usbf_sie_tx.v" "$D/usbf_device_core.v" "$OUT/usb_descriptor_video.v" "$D/usb_uvc_core.v" "$RTL/tb_oss_uvc.sv")
    ;;
  ref*)
    INCS=("-I$RTL")
    FILES=("$RTL/usbclass_dev.sv" "$RTL/uc_func.sv" "$RTL/uc_msc.sv" "$RTL/uc_hid.sv" "$RTL/uc_ncm.sv" "$RTL/uc_uvc.sv" "$RTL/uc_uac.sv" "$RTL/tb_usbclass.sv")
    ;;
  *) echo "unknown config $NAME"; exit 2 ;;
esac
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native CARGO_PROFILE_RELEASE_DEBUG=0
# one target dir per config: a dir shared by different designs handed back another design's binary (the pcie4 lesson)
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${UC_TARGET_ROOT:-/mnt/bulk/carc-target}/${UC_TARGET_PREFIX:-usbclass}-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usbclass/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
# shellcheck disable=SC2086
exec taskset -c "$CPUS" prlimit --as=17179869184 -- "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "${GARGS[@]}" "${INCS[@]}" \
  "$OUT/shell.sv" "${FILES[@]}" --rust-dep usbclass-carc="$HERE/crates/usbclass-carc"
