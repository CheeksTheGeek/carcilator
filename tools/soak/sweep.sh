#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep of a memory-family reference controller. Builds every configuration of the family's gate matrix ONCE (the family's own tools/<fam>/build.sh,
# the same arguments and directory names as tools/<fam>/run_all.sh, so a scratch directory shared with run_all.sh reuses its models), then runs every
# configuration with `+SEED=<n>` for every seed, in parallel under `taskset -c $CPUS`. A run counts as PASS only with its `<FAM>: PASS` line, its
# `<FAM> VIOLATIONS: 0` line and, where the family prints them, DEVICE-DETECTED == BFM EXPECTED-DETECTIONS; a timeout is a failure.
# Usage: tools/soak/sweep.sh <family> <scratch dir> <seeds> [extra plusargs ...]
#   family: ddr1 ddr2 ddr3 ddr4 ddr5 lpddr1 lpddr2 lpddr4 lpddr4x-nvm lpddr5 lpddr6 gddr4 gddr5 gddr5x gddr6 gddr7 hbm2 hbm3 hbm4 sphbm4
#   seeds : N (seeds 1..N), A-B (inclusive range) or a comma list (7,11,13)
#   extra plusargs go to every run BEFORE the configuration's own plusargs (the first occurrence of a plusarg wins, so +NTXN=100000 for a long soak
#   overrides a configuration's +NTXN=1500)
# Output: one line per failing run (config, seed, log path), then `<FAM> SWEEP <config>: <pass>/<total> PASS` per config and overall. Exit status 1 on any failure.
# Env: JOBS (parallel runs, default 28), RUN_TIMEOUT (s per run, default 1800), ONLY (extended regex: only configurations whose name matches),
#      BUILD_ONLY=1 (build and stop), CPUS (default 1-15,17-31), CARC / CARC_SRC (Carcilator binary and source tree), SWEEP_TARGET_PREFIX (default
#      /mnt/bulk/carc-target/seeds: Carcilator target directory prefix, one directory per built configuration), TMPDIR.
set -u
FAM=${1:?family}; S=${2:?scratch dir}; SEEDS=${3:?seeds}; shift 3
EXTRA="$*"
HERE=$(cd "$(dirname "$0")/../.." && pwd)
CPUS=${CPUS:-1-15,17-31}
JOBS=${JOBS:-28}
RUN_TIMEOUT=${RUN_TIMEOUT:-1800}
ONLY=${ONLY:-.}
PFX=${SWEEP_TARGET_PREFIX:-/mnt/bulk/carc-target/seeds}
mkdir -p "$S"
S=$(cd "$S" && pwd)
export TMPDIR=${TMPDIR:-$S/tmp}
mkdir -p "$TMPDIR"
export PATH=/root/.cargo/bin:$PATH
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
  export DDR3_CARGO_TARGET=$CARGO_TARGET_DIR DDR4_CARGO_TARGET=$CARGO_TARGET_DIR DDR5_CARGO_TARGET=$CARGO_TARGET_DIR LPDDR4_CARGO_TARGET=$CARGO_TARGET_DIR
  export LPDDR5_CARGO_TARGET=$CARGO_TARGET_DIR HBM2_CARGO_TARGET=$CARGO_TARGET_DIR HBM4_CARGO_TARGET=$CARGO_TARGET_DIR
  export LPDDR6_CARGO_TARGET=$CARGO_TARGET_DIR GDDR6_CARGO_TARGET=$CARGO_TARGET_DIR GDDR7_CARGO_TARGET=$CARGO_TARGET_DIR HBM3_CARGO_TARGET=$CARGO_TARGET_DIR
  export LPDDR1_CARGO_TARGET=$CARGO_TARGET_DIR LPDDR2_CARGO_TARGET=$CARGO_TARGET_DIR NVM_PARAMS_TARGET=$CARGO_TARGET_DIR GDDR4_CARGO_TARGET=$CARGO_TARGET_DIR
  export GDDR5_CARGO_TARGET=$CARGO_TARGET_DIR GDDR5X_CARGO_TARGET=$CARGO_TARGET_DIR SPHBM4_CARGO_TARGET=$CARGO_TARGET_DIR
  export DDR1_CARGO_TARGET=$CARGO_TARGET_DIR DDR2_CARGO_TARGET=$CARGO_TARGET_DIR
fi

case "$SEEDS" in
  *,*) SEEDLIST=${SEEDS//,/ } ;;
  *-*) SEEDLIST=$(seq "${SEEDS%-*}" "${SEEDS#*-}" | tr '\n' ' ') ;;
  *) SEEDLIST=$(seq 1 "$SEEDS" | tr '\n' ' ') ;;
esac

# ------------------------------------------------------------------------------------------------ the matrices (as tools/<fam>/run_all.sh builds them)
# BUILDS: one line per model: <dir name>|<build.sh arguments, DIR = the output directory>
# RUNS  : one line per run  : <run name>|<dir name>|<plusargs>
BUILDS=""; RUNS=""
add() { # dir, build args, then run variants "name|args" (default: one run named after the dir, no plusargs)
  local d=$1 b=$2 v; shift 2
  BUILDS+="$d|$b"$'\n'
  if [ $# -eq 0 ]; then RUNS+="$d|$d|"$'\n'; else for v in "$@"; do RUNS+="${v%%|*}|$d|${v#*|}"$'\n'; done; fi
}
case "$FAM" in
  ddr3)
    C="-b 1 -G NTXN=3000 -G PD_EVERY=300 -G SR_EVERY=500"
    for m in 4:DDR3-1600K 8:DDR3-800D 8:DDR3-1066F 8:DDR3-1333H 8:DDR3-1600K 8:DDR3-1866M 8:DDR3-2133N 16:DDR3-1333H 16:DDR3-1600K 16:DDR3-2133N; do
      w=${m%%:*}; b=${m##*:}; add "x${w}_${b#DDR3-}" "$w $b DIR $C"
    done ;;
  ddr2)
    # as tools/ddr2/run_all.sh: width:bin:burst length:additive latency:interleave:density
    C="-G NTXN=3000 -G PD_EVERY=300 -G SR_EVERY=500"
    for m in 4:DDR2-800E:4:0:0:1024 8:DDR2-400B:4:0:0:512 8:DDR2-533B:8:0:0:1024 8:DDR2-667C:4:2:1:1024 8:DDR2-800C:8:3:0:2048 8:DDR2-800D:4:1:0:1024 8:DDR2-800E:8:0:1:1024 16:DDR2-667D:4:0:0:1024 16:DDR2-800D:8:5:0:2048 16:DDR2-800E:4:4:1:256; do
      IFS=: read -r w b bl al il dens <<< "$m"; add "x${w}_${b#DDR2-}_bl${bl}_al${al}_il${il}_d${dens}" "$w $b DIR -b $bl -A $al -I $il -d $dens $C"
    done ;;
  ddr1)
    # as tools/ddr1/run_all.sh: width:bin:burst length:interleave:density:cl x2
    C="-G NTXN=3000 -G PD_EVERY=300 -G SR_EVERY=500"
    for m in 4:DDR400B:4:0:512:0 8:DDR400A:8:0:1024:5 8:DDR400B:4:1:1024:0 8:DDR400C:8:1:256:0 8:DDR333B:4:0:1024:5 8:DDR266A:2:0:512:4 8:DDR266B:8:0:1024:5 8:DDR200:4:0:128:5 16:DDR400B:8:0:1024:6 16:DDR333B:4:1:512:0; do
      IFS=: read -r w b bl il dens cl <<< "$m"; add "x${w}_${b#DDR}_bl${bl}_il${il}_d${dens}_c${cl}" "$w $b DIR -b $bl -I $il -d $dens -c $cl $C"
    done ;;
  ddr4)
    C="-b 1 -G NTXN=3000 -G PD_EVERY=700 -G SR_EVERY=1100"
    for w in 8 16; do for g in DDR4-1600K DDR4-2400R DDR4-3200AA; do add "x${w}_${g#DDR4-}" "$w $g DIR $C" "x${w}_${g#DDR4-}|+TESTMASK=7ffff"; done; done
    add x4_2400R "4 DDR4-2400R DIR $C" "x4_2400R|+TESTMASK=7ffff"
    add x8_3200AA_freq "8 DDR4-3200AA DIR $C -t 938 -t2 625" "x8_3200AA_freq|+TESTMASK=7ffff"
    # (hot devices need a refresh every tREFI / 2 that the random traffic does not give: only the short run is valid; leave this config out of a long soak with ONLY)
    add x8_2400R_hot "8 DDR4-2400R DIR $C -G HOT=1" "x8_2400R_hot|+TESTMASK=2000 +NTXN=300"
    add x8_1600K_r2 "8 DDR4-1600K DIR $C -R 2" "x8_1600K_r2|+TESTMASK=0 +NTXN=3000"
    add x8_2400R_r4 "8 DDR4-2400R DIR $C -R 4" "x8_2400R_r4|+TESTMASK=0 +NTXN=3000"
    add x8_2400R_hand "8 DDR4-2400R DIR $C -H $HERE/tools/ddr4/hand_DDR4-2400R_x8.svh" "x8_2400R_hand|+TESTMASK=7ffff" ;;
  ddr5)
    for c in 4:4800B 8:3200A 8:4800B 8:6400C 16:4800B 16:5600B; do
      w=${c%%:*}; g=${c##*:}; b=${g: -1}; g=${g%?}; n="x${w}_${c##*:}"; P="+NTXN=1500 +PD_EVERY=250 +SR_EVERY=400"
      if [ "$c" = 8:4800B ]; then add "$n" "$w $g $b DIR" "$n|$P" "${n}_fgr1|$P +FGR=1" "${n}_fgr2|$P +FGR=2"
      else add "$n" "$w $g $b DIR" "$n|$P"; fi
    done ;;
  lpddr4)
    for c in 533:8:1 1600:4:1 2133:16:1 3200:8:2 3733:8:1 4267:8:1 3200:1:1; do
      IFS=: read -r rate dens ch <<< "$c"; add "r${rate}_d${dens}_c${ch}" "$rate $dens $ch DIR -G NTXN=400 -G RFM=8"
    done ;;
  lpddr5)
    # as tools/lpddr5/run_all.sh: label kind width grade tck ckr org density feat [build args]; every run is +TESTS=1d7f +FEAT=<feat>
    while read -r label kind w grade tck ckr org dens feat rest; do
      [ -z "$label" ] && continue
      add "$label" "$kind $w $grade $tck $ckr $org DIR -d $dens $rest" "$label|+NTXN=250 +TESTS=1d7f +FEAT=$feat"
    done <<'CFG'
l5_x16_6400_bg_dbi L5 16 6400 1250 4 BG 16 343 -2 2500 2 B16
l5_x16_6400_bg_ecc L5 16 6400 1250 4 BG 16 1fc -2 2500 2 B16
l5_x16_5500_bg_mwr L5 16 5500 1455 4 BG 16 3d3 -2 2500 2 B16 -G RFM_IMT=8
l5_x8_6400_bg L5 8 6400 1250 4 BG 8 1a8 -2 2500 2 B16
l5_x16_3200_b16 L5 16 6400 1250 2 B16 16 253 -2 2500 2 B16
l5_x16_6400_b8 L5 16 6400 1250 4 B8 16 3e0 -2 2500 2 B16
l5x_x16_8533_bg_ecc L5X 16 8533 938 4 BG 16 1bc -2 1875 2 B16
l5x_x16_7500_bg_dbi L5X 16 7500 1067 4 BG 16 3d3 -2 2134 2 B16 -G RFM_IMT=16
l5x_x16_2133_b16_to_8533 L5X 16 8533 1875 2 B16 16 343 -2 938 4 BG
CFG
    ;;
  lpddr6)
    for r in 16:2500:1 16:1252:4 16:628:9; do IFS=: read -r dens tck band <<< "$r"; add "d${dens}_t${tck}" "$dens $tck $band DIR"; done
    # the data-path variants of tools/lpddr6/run_all.sh (MR3 DBI / MR23 link ECC)
    for v in dbi ecc edc mixa mixb; do add "d16_t2500_$v" "16 2500 1 DIR -v $v"; done ;;
  gddr6)
    for g in G12 G14 G16 G18 G20; do
      if [ $g = G16 ]; then add $g "16 $g DIR -G NTXN=400" "$g|" "G16_x8|+X8=1" "G16_pc|+PC=1" "G16_qdr|+QDR=1" "G16_x8_pc_qdr|+X8=1 +PC=1 +QDR=1"
      else add $g "16 $g DIR -G NTXN=400"; fi
    done ;;
  gddr7)
    for m in 16:143 12:167 8:200 32:250; do add "d${m%%:*}_w${m##*:}" "${m%%:*} ${m##*:} DIR -G PD_EVERY=250 -G SR_EVERY=400" "d${m%%:*}_w${m##*:}|+NTXN=1500"; done
    add nrz_d16_w500 "16 500 DIR -G PD_EVERY=250 -G SR_EVERY=400 -G NRZ=1" "nrz_d16_w500|+NTXN=1500" ;;
  hbm2)
    # as tools/hbm2/run_all.sh: name, grade, build arguments (default model override -o tRC=56000)
    C="-G NTXN=1500 -G PD_EVERY=7 -G SR_EVERY=41 -G MRS_EVERY=9"
    add pc20 "20 DIR -m pc -o tRC=56000 $C"
    add pc16 "16 DIR -m pc -o tRC=56000 $C"
    add pc24 "24 DIR -m pc -o tRC=56000 $C"
    add pc28_8gb "28 DIR -m pc -O 4 -o tRC=56000 $C"
    add pc32 "32 DIR -m pc -o tRC=56000 $C"
    add pc36 "36 DIR -m pc -o tRC=56000 $C"
    add pc20_capar "20 DIR -m pc -f '--capar' -o tRC=56000 $C"
    add lg16 "16 DIR -m legacy -o tRC=56000 $C"
    add lg10 "10 DIR -m legacy -f '--nobg --bl 4' -o tRC=56000 $C"
    add pc20_faw "20 DIR -m pc -o 'tRC=56000;tRRDS=2000;tRRDL=3000' $C"
    add pc20_port "20 DIR -m pc -f '--dbi-w 0 --dbi-r 0' -G PORT=1 -G HP=12000 -G INIT3_PS=120000000 -o tRC=56000 $C"
    # the loopback testbench (rtl/hbm2_ref_ctrl/tb_hbm2_lb.sv): deterministic, the seed does not change it
    add pc20_lb "20 DIR -m pc -T rtl/hbm2_ref_ctrl/tb_hbm2_lb.sv -o tRC=56000" ;;
  hbm4)
    # as tools/hbm4/run_all.sh: die, height, rate, then the build arguments; every run is +NTXN=4000
    C="-G PD_EVERY=3 -G SR_EVERY=4"
    for r in 4800 6400 8000; do add "g24_h8_$r" "24 8 $r DIR $C" "g24_h8_$r|+NTXN=4000"; done
    add g32_h16_6400 "32 16 6400 DIR $C" "g32_h16_6400|+NTXN=4000"
    add g24_h4_5600 "24 4 5600 DIR $C" "g24_h4_5600|+NTXN=4000"
    add feat_6400 "24 8 6400 DIR $C -G WDBI=1 -G RDBI=1 -G WPAR=1 -G RPAR=1 -G MD=1" "feat_6400|+NTXN=4000"
    add port_6400 "24 8 6400 DIR $C -G PORT=1 -G INIT3_US=40" "port_6400|+NTXN=4000"
    add port_row_6400 "24 8 6400 DIR $C -G PORT=2 -G INIT3_US=40" "port_row_6400|+NTXN=4000"
    add sphbm4_6400 "24 8 6400 DIR -s $C" "sphbm4_6400|+NTXN=4000"
    # the loopback / DCM testbench (rtl/hbm4_ref_ctrl/tb_hbm4_lb.sv): deterministic, the seed does not change it
    add lb_6400 "24 8 6400 DIR -T tb_hbm4_lb.sv" "lb_6400|+NTXN=4000"
    add lbp_6400 "24 8 6400 DIR -T tb_hbm4_lb.sv -G WPAR=1 -G MD=1 -G PL=2" "lbp_6400|+NTXN=4000" ;;
  hbm3)
    C="-G NTXN=1500 -G PD_EVERY=7 -G SR_EVERY=11 -G MRS_EVERY=9"
    for r in 48 52 56 60 64 68 72 76 80; do add "r$r" "$r DIR $C"; done
    add r64_feat "64 DIR $C -f '--wdbi --rdbi --wpar --rpar --pl 2 --capar --md --sevr'"
    add r80_feat4 "80 DIR $C -f '--wdbi --rdbi --wpar --rpar --pl 4 --capar --md --sevr'"
    add r64_h4 "64 DIR $C -s 4 -d 8"; add r64_h12 "64 DIR $C -s 12 -d 16"; add r64_h16 "64 DIR $C -s 16 -d 32"
    add r72_pl "72 DIR $C -f '--wpar --rpar --pl 1 --wl 8 --rl 22'"
    add r64_port "64 DIR $C -G PORT=1 -G INIT3_PS=80000000"; add r64_port_row "64 DIR $C -G PORT=2 -G INIT3_PS=80000000"
    # the loopback / DCM testbench (rtl/hbm3_ref_ctrl/tb_hbm3_lb.sv): deterministic, the seed does not change it
    add lb "64 DIR -T rtl/hbm3_ref_ctrl/tb_hbm3_lb.sv -f '--wdbi --rdbi'"; add lb_par "64 DIR -T rtl/hbm3_ref_ctrl/tb_hbm3_lb.sv -f '--wdbi --rdbi --wpar --rpar --pl 2 --md'" ;;
  lpddr1)
    # as tools/lpddr1/run_all.sh: width:density:grade:bin[:tck[:CL0[:BL0[:IO_1V2[:DQSS_D]]]]], every run is the default stimulus (+SEED only)
    for c in 32:512:4:0 16:512:4:1 32:1024:3:0 16:2048:2:1 16:64:0:0 32:128:1:0 16:256:2:0 32:2048:4:1:6000:2:8 16:1024:3:1:5400:4:16 32:256:2:0:7500:3:2 16:512:4:0::::1 32:512:3:0::::0:1349; do
      IFS=: read -r w dens g b tck cl bl io dqss <<< "$c"
      a="$w $dens $g $b DIR -G NTXN=300"
      [ -n "${tck:-}" ] && a+=" -t $tck"; [ -n "${cl:-}" ] && a+=" -G CL0=$cl"; [ -n "${bl:-}" ] && a+=" -G BL0=$bl"; [ -n "${io:-}" ] && a+=" -G IO_1V2=$io"; [ -n "${dqss:-}" ] && a+=" -G DQSS_D=$dqss"
      add "$(echo "$c" | tr ':' '_')" "$a"
    done ;;
  lpddr2)
    # as tools/lpddr2/run_all.sh: kind:width:density:bin[:rdb:rb8:nvm_trcd_ps]
    for c in S4:16:4Gb:800 S4:32:2Gb:1066 S4:16:1Gb:333 S4:32:512Mb:533 S4:16:6Gb:667 S4:8:1Gb:400 S2:16:1Gb:800 S2:32:512Mb:400 S2:8:256Mb:933 NVM:16:1Gb:800 NVM:32:1Gb:400:64:0:60000 NVM:16:1Gb:200:32:1:100000 NVM:8:512Mb:466 NVM:32:2Gb:1066:128:0:15000; do
      IFS=: read -r kind width dens bin rdb rb8 trcd <<< "$c"
      a="$kind $width $dens $bin DIR"
      [ -n "${rdb:-}" ] && a+=" -n $rdb $rb8 $trcd"
      add "$(echo "$c" | tr ':' '_')" "$a -G NTXN=1500"
    done ;;
  gddr4)
    # as tools/gddr4/run_all.sh: name:density:page:bin[:tck]; the mode run of the 1 Gb / 2 KB / GDDR4-3200 model with every mode on
    for c in g1_2k_3200:1024:2:GDDR4-3200 g1_4k_3200:1024:4:GDDR4-3200 m512_2k_3200:512:2:GDDR4-3200 m512_4k_3200:512:4:GDDR4-3200 m256_3200:256:2:GDDR4-3200 g1_2k_2800:1024:2:GDDR4-2800 g1_2k_2400:1024:2:GDDR4-2400 g1_2k_2000:1024:2:GDDR4-2000 g1_2k_2000_1500:1024:2:GDDR4-2000:1500; do
      IFS=: read -r name dens page bin tck <<< "$c"
      a="$dens $page $bin DIR -G NTXN=400"; [ -n "${tck:-}" ] && a+=" -t $tck"
      if [ "$name" = g1_2k_3200 ]; then add "$name" "$a" "$name|" "${name}_modes|+RDBI=1 +WDBI=1 +AC=1 +PRE=4 +WL=4 +CLX=1 +TERM=3 +CATERM=2 +MF=1"; else add "$name" "$a"; fi
    done ;;
  gddr5)
    # as tools/gddr5/run_all.sh: name:width:mf:density idx:grade idx, plain and +DBI=1 +BG=1
    for c in x32g4:32:0:3:0 x32g5:32:0:4:1 x32g6:32:0:3:2 x32g7:32:0:0:3 x32g8:32:0:2:4 x16m0g6:16:0:3:2 x16m1g6:16:1:3:2 x16m1g8:16:1:1:4; do
      IFS=: read -r name w mf dens grade <<< "$c"
      add "$name" "$w $mf $dens $grade DIR -G NTXN=300" "$name|" "${name}_dbi_bg|+DBI=1 +BG=1"
    done ;;
  gddr5x)
    # as tools/gddr5x/run_all.sh: plain, +DBI=1 +BG=1, the QDR mode, QDR with DBI / bank groups / DQ read preamble
    for c in x32q10:32:0:0:0 x32q11:32:0:1:1 x32q12:32:0:2:2 x32q13:32:0:3:3 x32q14:32:0:4:4 x16m0q12:16:0:2:2 x16m1q12:16:1:2:2 x16m1q14:16:1:3:4; do
      IFS=: read -r name w mf dens grade <<< "$c"
      add "$name" "$w $mf $dens $grade DIR -G NTXN=300" "$name|" "${name}_dbi_bg|+DBI=1 +BG=1" "${name}_qdr|+QDR=1" "${name}_qdr_dbi_bg_pre|+QDR=1 +DBI=1 +BG=1 +PRE=1"
    done ;;
  sphbm4)
    # as tools/sphbm4/run_all.sh: bin:period_fs:height:die, the 16-high / 4-high / AW_L = 2 / metadata variants; every run is +NTXN=400
    C="-G PD_EVERY=2 -G SR_EVERY=3"
    for c in 0:250000:8:32 1:200000:8:24 2:125000:8:32; do IFS=: read -r bin per ht die <<< "$c"; add "b${bin}_p${per}_h${ht}_g${die}" "$bin $per $ht $die DIR $C" "b${bin}_p${per}_h${ht}_g${die}|+NTXN=400"; done
    add g32_h16 "0 250000 16 32 DIR $C" "g32_h16|+NTXN=400"
    add g24_h4 "0 250000 4 24 DIR $C" "g24_h4|+NTXN=400"
    add aw2 "0 250000 8 32 DIR -a 2 $C" "aw2|+NTXN=400"
    add md "0 250000 8 32 DIR $C -G MD=1" "md|+NTXN=400"
    add fast_b2_p68000 "2 68000 8 32 DIR $C" "fast_b2_p68000|+NTXN=400" ;;
  lpddr4x-nvm)
    # as tools/lpddr4x-nvm/run_all.sh: proto:bl:density_mbit:rate
    for c in 1:16:256:3200 1:16:256:533 1:16:256:4266 0:16:256:1600 1:32:256:3200 2:16:256:2133 3:16:256:3200 3:32:256:1066; do
      IFS=: read -r proto bl dens rate <<< "$c"
      add "p${proto}_bl${bl}_d${dens}_r${rate}" "$proto $bl $dens $rate DIR"
    done ;;
  *) echo "unknown family $FAM (ddr1 ddr2 ddr3 ddr4 ddr5 lpddr1 lpddr2 lpddr4 lpddr4x-nvm lpddr5 lpddr6 gddr4 gddr5 gddr5x gddr6 gddr7 hbm2 hbm3 hbm4 sphbm4)"; exit 2 ;;
esac
FU=$(echo "$FAM" | tr a-z A-Z)

# ------------------------------------------------------------------------------------------------ build every model once
nbuild_fail=0
while IFS='|' read -r d bargs; do
  [ -z "$d" ] && continue
  echo "$d" | grep -Eq "$ONLY" || continue
  [ -x "$S/$d/obj/Vtb" ] && continue
  mkdir -p "$S/$d"
  cmd=${bargs//DIR/$S/$d}
  if ! ( export CARCILATOR_TARGET_DIR="$PFX-$FAM-$d"; eval "timeout 3000 taskset -c $CPUS $HERE/tools/$FAM/build.sh $cmd" > "$S/$d.build.log" 2>&1 ); then
    echo "$d: BUILD FAILED (see $S/$d.build.log)"; nbuild_fail=$((nbuild_fail + 1))
  fi
done <<< "$BUILDS"
[ "${BUILD_ONLY:-0}" = 1 ] && { echo "$FU SWEEP: builds done, $nbuild_fail failed"; exit "$nbuild_fail"; }

# ------------------------------------------------------------------------------------------------ the runs
R=$S/sweep-$FAM
mkdir -p "$R"
JOBFILE=$R/jobs.txt; RES=$R/results.txt
: > "$JOBFILE"; : > "$RES"
while IFS='|' read -r name d args; do
  [ -z "$name" ] && continue
  echo "$name" | grep -Eq "$ONLY" || continue
  [ -x "$S/$d/obj/Vtb" ] || continue
  for s in $SEEDLIST; do echo "$name|$d|$s|$args" >> "$JOBFILE"; done
done <<< "$RUNS"

run_one() {
  local line=$1 name d s args log pass viol det exp rc
  IFS='|' read -r name d s args <<< "$line"
  log=$R/$name.seed$s.log
  # shellcheck disable=SC2086
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$S/$d/obj/Vtb" $EXTRA $args +SEED=$s > "$log" 2>&1
  rc=$?
  pass=$(grep -m1 "^$FU: PASS" "$log"); viol=$(grep -m1 "^$FU VIOLATIONS:" "$log")
  det=$(grep -m1 "^$FU DEVICE-DETECTED:" "$log" | sed "s/^$FU DEVICE-DETECTED: //")
  exp=$(grep -m1 "^$FU BFM EXPECTED-DETECTIONS:" "$log" | sed "s/^$FU BFM EXPECTED-DETECTIONS: //")
  if [ -n "$pass" ] && [ "$viol" = "$FU VIOLATIONS: 0" ] && { [ -z "$exp" ] || [ "$det" = "$exp" ]; }; then echo "PASS $name $s"
  else echo "FAIL $name $s rc=$rc ${pass:-no-PASS-line} / ${viol:-no-VIOLATIONS-line} / detected[$det] expected[$exp] $log"; fi
}
export -f run_one
export R S EXTRA RUN_TIMEOUT CPUS FU
xargs -P "$JOBS" -I{} bash -c 'run_one "$1"' _ {} < "$JOBFILE" >> "$RES"

total=$(wc -l < "$RES"); npass=$(grep -c '^PASS' "$RES")
grep '^FAIL' "$RES" | sort
for n in $(cut -d' ' -f2 "$RES" | sort -u); do
  t=$(awk -v n="$n" '$2 == n' "$RES" | wc -l); p=$(awk -v n="$n" '$1 == "PASS" && $2 == n' "$RES" | wc -l)
  echo "$FU SWEEP $n: $p/$t PASS"
done
echo "$FU SWEEP: $npass/$total PASS (seeds: $(echo "$SEEDLIST" | wc -w), extra plusargs: ${EXTRA:-none}, build failures: $nbuild_fail)"
[ "$npass" = "$total" ] && [ "$total" -gt 0 ] && [ "$nbuild_fail" = 0 ]
