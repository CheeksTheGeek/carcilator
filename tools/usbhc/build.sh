#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build one usbhc testbench with Carcilator: the xdma AXI Bridge shell (tools/xdma/gen_shell.py, built from
# tools/usbhc/samples/usbhc_bridge.json) with `usbhc_carc::Shell` as its foreign module, the AXI adapters (rtl/usbhc_ref/axi_adapt.sv) and
# one xHCI user design: the Rust controller model (USER=model) or the SV reference controller (USER=ref, rtl/usbhc_ref/xhci_ref.sv).
# Usage: tools/usbhc/build.sh <name> <out dir> [--user model|ehci|ohci|uhci|ref] [--plug 1=fs,3=ss] [--pins 1=fs,2=hs] [-- extra carcilator args]
# Run:   <out dir>/obj/Vtb +PCIE4_HOST=usbhc_xhci +PCIE4_CHECK [+USBHC_FAULT=.. +USBHC_MFAULT=.. +USBHC_SEED=n +USBHC_PORT=n +USBHC_IRQ]
# Env: USBHC_TARGET_ROOT (parent of the Carcilator target dirs, default /mnt/bulk/carc-target; the dir is usbhc-<name>), CARC, CARC_SRC, CPUS, TMPDIR.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; OUT=$2; shift 2
USER=model; PINS=; PLUG=1=fs
while [ $# -gt 0 ]; do
  case "$1" in
    --user) USER=$2; shift 2 ;;
    --plug) PLUG=$2; shift 2 ;;
    --pins) PINS=$2; shift 2 ;;
    --) shift; break ;;
    *) echo "unknown option $1"; exit 2 ;;
  esac
done
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-e97c/release/carcilator}
CARC_SRC=${CARC_SRC:-/mnt/bulk/carc-scratch-models/carc-e97c}
CPUS=${CPUS:-1-15,17-31}
[ -f "$CARC_SRC/crates/carcilator-rt/Cargo.toml" ] || { echo "CARC_SRC=$CARC_SRC has no crates/carcilator-rt"; exit 1; }
for c in pcie4-carc xdma-carc usb3-pipe-carc usbhc-carc; do
  sed "s|@CARC_RT@|$CARC_SRC/crates/carcilator-rt|" "$HERE/crates/$c/Cargo.toml.in" > "$HERE/crates/$c/Cargo.toml"
done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
# PCI class code of the user design (xHCI 0C0330, EHCI 0C0320, OHCI 0C0310, UHCI 0C0300: base class 0Ch, subclass 03h, programming interface)
case "$USER" in ehci) CLASS=0C0320 ;; ohci|litex) CLASS=0C0310 ;; uhci) CLASS=0C0300 ;; *) CLASS=0C0330 ;; esac
sed "s/0C0330/$CLASS/" "$HERE/tools/usbhc/samples/usbhc_bridge.json" > "$OUT/bridge.json"
python3 -I "$HERE/tools/xdma/gen_shell.py" "$OUT/bridge.json" "$OUT/shell.sv"
sed -i 's|xdma_carc::XdmaCore|usbhc_carc::Shell|' "$OUT/shell.sv"
python3 -I "$HERE/tools/usbhc/gen_tb.py" --shell "$OUT/shell.sv" --user "$USER" --plug "$PLUG" --pins "$PINS" --out "$OUT/tb.sv" ${TB_ARGS:-}
FILES=("$OUT/shell.sv" "$HERE/rtl/usbhc_ref/axi_adapt.sv")
[ "$USER" = ref ] && FILES+=("$HERE/rtl/usbhc_ref/xhci_ref.sv")
# the third-party OHCI core of LiteX: generated Verilog from the pinned pythondata-misc-usb_ohci checkout (never committed; set LITEX_OHCI_V to the file)
if [ "$USER" = litex ]; then
  [ -f "${LITEX_OHCI_V:-}" ] || { echo "LITEX_OHCI_V must name UsbOhciWishbone_Dw32_Pc1_Pf48000000.v"; exit 2; }
  # SpinalHDL writes its combinational logic as `always @ (*)`; IEEE 1800-2023 9.2.2.2.2: "always_comb automatically executes once at time zero, whereas
  # always @* waits until a change occurs", so an output of a constant or never-changing input stays X in a four-state run (the buffer address of the core's
  # data DMA did). The copy in the output directory (the pinned file is not touched) uses always_comb.
  sed 's/always @ (\*)/always_comb/' "$LITEX_OHCI_V" > "$OUT/litex_ohci_core.v"
  FILES+=("$OUT/litex_ohci_core.v" "$HERE/rtl/usbhc_ref/litex_ohci_adapt.sv")
fi
case "$PINS" in *=fs*|*=hs*) FILES+=("$HERE/rtl/usb_ref/usb_dev_utmi.sv") ;; esac
case "$PINS" in *=ss*) FILES+=("$HERE/rtl/usb3_ref/usb3_dev_pipe.sv") ;; esac
FILES+=("$OUT/tb.sv")
export PATH=/root/.cargo/bin:$PATH CARGO_BUILD_JOBS=4 CARCILATOR_CODEGEN=native CARGO_PROFILE_RELEASE_DEBUG=0
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-${USBHC_TARGET_ROOT:-/mnt/bulk/carc-target}/usbhc-$NAME}
export TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/usbhc/tmp}
mkdir -p "$TMPDIR"
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal "$@" \
  "${FILES[@]}" --rust-dep usbhc-carc="$HERE/crates/usbhc-carc"
