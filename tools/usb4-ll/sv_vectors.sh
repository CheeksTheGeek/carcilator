#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The SystemVerilog Gen 4 lane engine against the Rust codec: the vectors of crates/usb4-ll/tests/sv_vectors.rs (Training Sequence Sets of both lanes, RS(504,480) blocks, De-skew Block,
# CL0s_EXIT block, scrambled and pre-coded Sets, Symbol coding) must be identical to the ones rtl/usb4_ll_ref/tb_g4_vec.sv prints from usb4_ll_g4.sv (iverilog).
# Env: CARGO_TARGET_DIR, TMPDIR (default /mnt/bulk/carc-scratch-models/usb4ll3), CPUS.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
T=${TMPDIR:-/mnt/bulk/carc-scratch-models/usb4ll3}/svvec
mkdir -p "$T"
cd "$HERE"
norm() { grep '^VEC' | sed 's/^VEC \(\S*\) 0*\(\S*\)$/VEC \1 \2/' | sort; }
taskset -c "${CPUS:-1-15,17-31}" cargo test --release -j4 -p usb4-ll --test sv_vectors -- --nocapture 2>/dev/null | norm > "$T/rust.txt"
iverilog -g2012 -o "$T/g4vec.vvp" rtl/usb4_ll_ref/usb4_ll_g4.sv rtl/usb4_ll_ref/tb_g4_vec.sv
vvp "$T/g4vec.vvp" | norm > "$T/sv.txt"
n=$(wc -l < "$T/rust.txt")
[ "$n" -ge 50 ] || { echo "sv_vectors: only $n Rust vectors"; exit 1; }
diff "$T/rust.txt" "$T/sv.txt" && echo "sv_vectors: $n vectors identical"
