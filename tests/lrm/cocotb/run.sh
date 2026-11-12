#!/bin/bash
# usage: run.sh <design.sv> <test_module>   e.g. run.sh top2.sv t2
# Builds the design (top module `top`) with cocotb's own Verilator main (cocotb/share/lib/verilator/verilator.cpp,
# unchanged) against carcilator's `--vpi` C++ shim and runs the cocotb tests natively. Needs a venv with cocotb:
#   uv venv $COCOTB_VENV && uv pip install -p $COCOTB_VENV/bin/python cocotb
# env: CARCILATOR_BIN, COCOTB_VENV, WORK (scratch). Prints cocotb's own summary; exit 0 means every test passed.
set -e
here=$(cd "$(dirname "$0")" && pwd)
V=${COCOTB_VENV:?set COCOTB_VENV}; W=${WORK:?set WORK}; mkdir -p $W/obj
S=$(echo $V/lib/python*/site-packages/cocotb)
export CARCILATOR_CODEGEN=native-only
(cd $W && timeout 900 $CARCILATOR_BIN --cc --exe --vpi --public-flat-rw $EXTRA_FLAGS -Wno-fatal --top-module top --timing --timescale 1ns/1ps \
  -CFLAGS -I$S/share/include -LDFLAGS "-Wl,-rpath,$S/libs -L$S/libs -lcocotbvpi_verilator" $here/$1 $S/share/lib/verilator/verilator.cpp -Mdir $W/obj)
export GPI_USERS="$($V/bin/cocotb-config --libpython);$($V/bin/cocotb-config --pygpi-entry-point)"
export PYTHONPATH=$here COCOTB_TEST_MODULES=$2 COCOTB_TOPLEVEL=top TOPLEVEL_LANG=verilog LIBPYTHON_LOC=$($V/bin/cocotb-config --libpython) \
  PATH=$V/bin:$PATH PYGPI_PYTHON_BIN=$V/bin/python COCOTB_RESULTS_FILE=$W/results.xml
timeout 120 $W/obj/Vtop 2>&1 | tee $W/out.txt | grep -E "TESTS=|FAIL|PASS" || true
grep -q "FAIL=0" $W/out.txt && ! grep -q "FAIL=[1-9]" $W/out.txt
