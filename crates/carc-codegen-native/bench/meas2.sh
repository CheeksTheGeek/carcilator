#!/bin/bash
# usage: meas2.sh name file top   (native-static vs Verilator -O3, 3-run median)
export RUSTC_WRAPPER= LC_ALL=C CARGO_TARGET_DIR=/mnt/bulk/carc-target/v2-fast2
C=/mnt/bulk/carc-target/v2-fast2/release/carcilator
V=/mnt/bulk/carc-ref/install/bin/verilator
export OBJCACHE=   # Verilator would otherwise use ccache and report a cached build
S=/dev/shm/carc-tmp-v2-fast2/m
mkdir -p $S; n=$1; f=$2; top=$3
now(){ date +%s.%N; }
med(){ sort -n | sed -n 2p; }
D=$S/r_$n; rm -rf $D $S/v_$n
s=$(now); CARCILATOR_CODEGEN=native $C --binary -Wno-fatal -Wno-lint --top-module $top --Mdir $D $f >$S/$n.log 2>&1; bt=$(echo "$(now)-$s"|bc)
s=$(now); $V --binary -O3 -Wno-fatal -Wno-lint --top-module $top --Mdir $S/v_$n $f >/dev/null 2>&1; vt=$(echo "$(now)-$s"|bc)
runs(){ for i in 1 2 3; do s=$(now); "$@" >$S/out.$$ 2>&1; echo "$(now)-$s"|bc; done | med; }
ro=$($D/Vtop | head -1); vo=$($S/v_$n/Vtop | head -1)
echo "$n build_native=${bt}s build_verilator=${vt}s run_native=$(runs $D/Vtop) run_verilator=$(runs $S/v_$n/Vtop) out_native=$ro out_verilator=$vo load=$(cut -d' ' -f1-3 /proc/loadavg)"
