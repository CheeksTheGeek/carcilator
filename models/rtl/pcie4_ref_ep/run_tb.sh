#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# Build and run tb/tb_pcie4_ref_ep.sv against pcie4_ref_ep.sv under Verilator 5 and (if installed) iverilog.
# Usage: run_tb.sh [config ...]   config = <AXI_W>:<ADDR_MODE>[:<BP>[:<USE_SEQ>[:<CQ_ST>[:<RC_ST>[:<RC_4>[:<RQ_ADDR>[:<CC_ST>[:<RQ_ST>]]]]]]]], default: all supported configurations.
#   ADDR_MODE: CQ/CC address-aligned; RQ_ADDR: RQ/RC address-aligned (the pairs are set separately); CC_ST/RQ_ST: straddled CC / RQ output (512).
# Build dirs live under /mnt/bulk/carc-scratch-models/refep (never /tmp). Every simulation is bounded by
# a watchdog inside the testbench plus `timeout 600`.
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SCRATCH="${REFEP_SCRATCH:-/mnt/bulk/carc-scratch-models/refep}"
mkdir -p "$SCRATCH"
CONFIGS=("$@")
if [ ${#CONFIGS[@]} -eq 0 ]; then
  CONFIGS=(64:0 64:1 128:0 128:1 256:0 256:1 512:0 64:0:0 256:1:0 64:0:1:1 256:1:1:1 512:0:1:1 512:0:1:1:1:0:0 512:0:1:1:0:1:0 512:0:1:1:1:1:1 512:0:0:1:1:1:1 256:0:1:1:0:1 256:1:1:1:0:1 256:0:0:1:0:1 \
    512:1:1:1 512:1:1:1:0:0:0:1 64:1:1:1:0:0:0:1 128:1:1:1:0:0:0:1 256:1:1:1:0:0:0:1 512:0:1:1:0:0:0:1 \
    512:0:1:1:0:0:0:0:1:0 512:0:1:1:0:0:0:0:0:1 512:0:1:1:1:0:0:0:1:1 512:0:1:1:1:1:1:0:1:1 512:0:0:1:1:1:0:0:1:1 512:0:1:0:1:0:0:0:1:1)
fi
fail=0
for cfg in "${CONFIGS[@]}"; do
  IFS=: read -r W AM BP SEQ CQS RCS RC4 RQA CCS RQS <<<"$cfg"
  BP="${BP:-1}"
  SEQ="${SEQ:-0}"
  CQS="${CQS:-0}"; RCS="${RCS:-0}"; RC4="${RC4:-0}"; RQA="${RQA:-0}"; CCS="${CCS:-0}"; RQS="${RQS:-0}"
  tag="w${W}_a${AM}_b${BP}_s${SEQ}_q${CQS}${RCS}${RC4}_r${RQA}_o${CCS}${RQS}"
  # ---- Verilator ----
  d="$SCRATCH/vl_$tag"
  rm -rf "$d"
  if ! taskset -c 1-2 timeout 600 verilator --binary --timing -Wall -Wno-fatal --Mdir "$d" \
        -GAXI_W="$W" -GADDR_MODE="$AM" -GBP="$BP" -GUSE_SEQ="$SEQ" -GCQ_ST="$CQS" -GRC_ST="$RCS" -GRC_4="$RC4" -GRQ_ADDR="$RQA" -GCC_ST="$CCS" -GRQ_ST="$RQS" --top-module tb_pcie4_ref_ep \
        "$HERE/pcie4_ref_ep.sv" "$HERE/ep_strad.sv" "$HERE/tb/tb_pcie4_ref_ep.sv" >"$SCRATCH/vl_$tag.build.log" 2>&1; then
    echo "verilator build FAILED for $cfg (see $SCRATCH/vl_$tag.build.log)"; fail=1; continue
  fi
  out="$(taskset -c 1-2 timeout 600 "$d/Vtb_pcie4_ref_ep" 2>&1)"
  echo "[verilator $cfg] $(echo "$out" | grep -E 'TB RESULT' )"
  echo "$out" | grep -E 'CHECK FAIL|TB INFO' | head -25
  echo "$out" | grep -q 'TB RESULT: PASS' || fail=1
  # ---- iverilog ----
  if command -v iverilog >/dev/null 2>&1; then
    if true; then
      vv="$SCRATCH/iv_$tag.vvp"
      if ! taskset -c 1-2 timeout 600 iverilog -g2012 -o "$vv" -Ptb_pcie4_ref_ep.AXI_W="$W" \
            -Ptb_pcie4_ref_ep.ADDR_MODE="$AM" -Ptb_pcie4_ref_ep.BP="$BP" -Ptb_pcie4_ref_ep.USE_SEQ="$SEQ" -Ptb_pcie4_ref_ep.CQ_ST="$CQS" -Ptb_pcie4_ref_ep.RC_ST="$RCS" -Ptb_pcie4_ref_ep.RC_4="$RC4" -Ptb_pcie4_ref_ep.RQ_ADDR="$RQA" -Ptb_pcie4_ref_ep.CC_ST="$CCS" -Ptb_pcie4_ref_ep.RQ_ST="$RQS" \
            "$HERE/pcie4_ref_ep.sv" "$HERE/ep_strad.sv" "$HERE/tb/tb_pcie4_ref_ep.sv" >"$SCRATCH/iv_$tag.build.log" 2>&1; then
        echo "iverilog build FAILED for $cfg (see $SCRATCH/iv_$tag.build.log)"; fail=1; continue
      fi
      out="$(taskset -c 1-2 timeout 600 vvp "$vv" 2>&1)"
      echo "[iverilog  $cfg] $(echo "$out" | grep -E 'TB RESULT')"
      echo "$out" | grep -E 'CHECK FAIL' | head -10
      echo "$out" | grep -q 'TB RESULT: PASS' || fail=1
    fi
  else
    echo "[iverilog $cfg] skipped (iverilog not installed)"
  fi
done
exit $fail
