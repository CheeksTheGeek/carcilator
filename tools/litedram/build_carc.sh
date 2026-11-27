#!/bin/bash
# Carcilator native build of the generated LiteDRAM core + patched unisims + our stand-ins. Heavy: run it in the background.
# usage: build_carc.sh <rundir> <tb.sv> [core.v] [patched-unisim-dir]
# env:   CORES (taskset list, default 1-2)  CARCILATOR_TARGET_DIR (default /mnt/bulk/carc-target/litedram-1)
#        EXTRA_MODELS (extra .v files, e.g. models/mmcm_sim.v together with a unisim dir lacking MMCME4_ADV.v)
# Writes <rundir>/c.log, ends with "rc=<exit>"; the model is <rundir>/obj/Vtb.
set -u
S=/mnt/bulk/carc-scratch-models/litedram
HERE=$(cd "$(dirname "$0")" && pwd)
R=$1; TB=$(readlink -f "$2"); CORE=${3:-$S/gen_wb/build/gateware/litedram_core.v}; U=${4:-$S/unisims_r}
export TMPDIR=/mnt/ssd/carc-ia/x1/tmp CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/litedram-1}
mkdir -p "$R"; cd "$R" || exit 1
rm -rf obj
taskset -c "${CORES:-1-2}" timeout "${BUILD_TIMEOUT:-5400}" /mnt/bulk/carc-target/models-bin-e97c/release/carcilator \
  --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal \
  "$TB" "$HERE/models/sip_serdes.v" ${EXTRA_MODELS:-} "$CORE" "$U"/*.v > c.log 2>&1
echo "rc=$?" >> c.log
