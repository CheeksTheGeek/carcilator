#!/bin/bash
# One-time environment for the LiteDRAM generator (uv, pinned commits). Scratch only, never /tmp.
set -euo pipefail
S=/mnt/bulk/carc-scratch-models/litedram
export TMPDIR=/mnt/ssd/carc-ia/x1/tmp
mkdir -p "$S" "$TMPDIR"
cd "$S"
[ -d venv ] || uv venv --python 3.12 venv
UV_LINK_MODE=copy uv pip install --python venv/bin/python \
  "migen   @ git+https://github.com/m-labs/migen@e19524c963a8342952840983047557707fbe0b6a" \
  "litex   @ git+https://github.com/enjoy-digital/litex@cb7527b6a2e731e6e126d34756ba2c1d9fb86f0a" \
  "litedram @ git+https://github.com/enjoy-digital/litedram@17c5b519091b4b13e53b3df00c9be17f70139ecd" \
  pyyaml
# Xilinx unisims are NOT copied into the repo: stage the needed ones into scratch.
U=/mnt/ct101/tools/Xilinx/2025.2/Vivado/data/verilog/src
mkdir -p unisims
for m in BUFG BUFGCE BUFGCE_DIV FDCE FDPE IDELAYCTRL IDELAYE3 IOBUF IOBUFDSE3 ISERDESE3 MMCME4_ADV ODELAYE3 OBUFDS OSERDESE3; do
  cp "$U/unisims/$m.v" unisims/
done
cp "$U/glbl.v" unisims/
