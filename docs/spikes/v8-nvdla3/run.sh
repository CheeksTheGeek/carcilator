#!/bin/bash
# Reducer runs of docs/spikes/v8-nvdla3.md.  usage: run.sh <gclk_cells.sv|gclk_bits.sv> NG NCYC tag
# Needs CARCILATOR_FORCE_FLATTEN=1 (else the hierarchy stays on the event kernel).
# CARC_NO_SPARSE_TRIG=1 here = the old text; at run time of the built exe it selects the dense round.
set -e
src=$1; ng=$2; nc=$3; tag=$4
export LC_ALL=C CARCILATOR_FORCE_FLATTEN=1 CARCILATOR_CODEGEN=native-only CARC_NATIVE_LOG=1
rm -rf nat_$tag
carcilator --binary --Mdir nat_$tag --main --timing -Wno-fatal -DNCYC=$nc -DNG=$ng --top-module tb $src
# A/B on one binary:
#   perf stat -e instructions,cycles taskset -c N ./nat_$tag/Vtb                          (sparse)
#   CARC_NO_SPARSE_TRIG=1 perf stat -e instructions,cycles taskset -c N ./nat_$tag/Vtb    (dense)
