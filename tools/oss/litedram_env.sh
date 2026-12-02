#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The uv venv of the LiteDRAM generator runs (tools/oss/ld_*.sh): the same pins as tools/litedram/setup.sh (litedram 17c5b519, litex cb7527b6, migen e19524c9),
# under $OSS/venv-litedram. Sourced by the scripts (`. litedram_env.sh`); creates the venv when it is missing and sets LD_PY to its Python.
# Env: see common.sh.
set -eu
LD_VENV=$OSS/venv-litedram
if [ ! -x "$LD_VENV/bin/litedram_gen" ]; then
  mkdir -p "$OSS"
  [ -d "$LD_VENV" ] || uv venv --python 3.12 "$LD_VENV"
  UV_LINK_MODE=copy uv pip install --python "$LD_VENV/bin/python" \
    "migen   @ git+https://github.com/m-labs/migen@e19524c963a8342952840983047557707fbe0b6a" \
    "litex   @ git+https://github.com/enjoy-digital/litex@cb7527b6a2e731e6e126d34756ba2c1d9fb86f0a" \
    "litedram @ git+https://github.com/enjoy-digital/litedram@17c5b519091b4b13e53b3df00c9be17f70139ecd" \
    pyyaml
fi
LD_PY=$LD_VENV/bin/python
