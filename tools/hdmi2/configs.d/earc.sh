# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Run table of the eARC end-to-end testbenches: the Common Mode Data Channel (earc_rx.sv + Rust TX model, tb_earc.sv) and the Differential Mode Audio Channel (dmac_src.sv,
# tb_dmac.sv). Format: see the top of tools/hdmi2/run_all.sh.
CONFIGS+=(
  "earc_cm|earc|"
  "dmac|dmac|"
)
RUNS+=(
  "earc_cm|PASS||heartbeats>=10,commas>=3,packets>=100,cds_reads>=1|"
  "earc_cm|FAIL:HDMI21-A1|+EARC_FAULT=1"
  "earc_cm|FAIL:HDMI21-A2|+EARC_FAULT=2"
  "earc_cm|FAIL:HDMI21-A4|+EARC_FAULT=4"
  "earc_cm|FAIL:HDMI21-A14|+EARC_FAULT=6"
  "earc_cm|FAIL:HDMI21-A15|+EARC_FAULT=7"
  "earc_cm|FAIL:HDMI21-A16|+EARC_FAULT=8"
  "earc_cm|FAIL:HDMI21-A17|+EARC_FAULT=9"
  "earc_cm|FAIL:HDMI21-A18|+EARC_FAULT=10"
  "earc_cm|FAIL:HDMI21-A19|+EARC_FAULT=11"
  "earc_cm|FAIL:HDMI21-A20|+EARC_FAULT=12"
  "earc_cm|FAIL:HDMI21-A22|+EARC_FAULT=14 +PROBE_DEV=1"
  "earc_cm|PASS|+PROBE_DEV=1|heartbeats>=10,cds_reads>=1|"
  "earc_cm|FAIL:HDMI21-A23|+EARC_FAULT=15"
  "earc_cm|FAIL:HDMI21-A24|+EARC_FAULT=16"
  "earc_cm|FAIL:HDMI21-A25|+EARC_FAULT=17"
  "earc_cm|FAIL:HDMI21-A27|+EARC_FAULT=18"
  "earc_cm|FAIL:HDMI21-A13|+EARC_FAULT=19 +HEARTBEATS=4"
  "earc_cm|FAIL:HDMI21-A35|+EARC_FAULT=20"
  "earc_cm|FAIL:HDMI21-A36|+EARC_FAULT=21"
  "earc_cm|FAIL:HDMI21-A37|+EARC_FAULT=22"
  "earc_cm|FAIL:HDMI21-A8|+MIN_COMMAS=1"
  "earc_cm|FAIL:HDMI21-A5|+EARC_FAULT=5"
  "dmac|PASS|+SCEN=0|subframes>=700,blocks>=2|"
  "dmac|FAIL:HDMI21-A38|+SCEN=0 +DMAC_FAULT=38"
  "dmac|FAIL:HDMI21-A39|+SCEN=0 +DMAC_FAULT=39"
  "dmac|FAIL:HDMI21-A40|+SCEN=0 +DMAC_FAULT=40"
  "dmac|FAIL:HDMI21-A41|+SCEN=0 +DMAC_FAULT=41"
  "dmac|FAIL:HDMI21-A42|+SCEN=0 +DMAC_FAULT=42"
  "dmac|FAIL:HDMI21-A43|+SCEN=0 +DMAC_FAULT=43"
  "dmac|FAIL:HDMI21-A44|+SCEN=0 +DMAC_FAULT=44"
  "dmac|FAIL:HDMI21-A45|+SCEN=0 +DMAC_FAULT=45"
  "dmac|PASS|+SCEN=1|subframes>=1000,blocks>=3|"
  "dmac|FAIL:HDMI21-A46|+SCEN=1 +DMAC_FAULT=46"
  "dmac|FAIL:HDMI21-A47|+SCEN=1 +DMAC_FAULT=47"
  "dmac|PASS|+SCEN=2|subframes>=300,blocks>=1|"
  "dmac|FAIL:HDMI21-A48|+SCEN=2 +DMAC_FAULT=48"
  "dmac|PASS|+SCEN=3|subframes>=700,blocks>=2,umsgs>=1|"
  "dmac|FAIL:HDMI21-A49|+SCEN=3 +DMAC_FAULT=49"
  "dmac|FAIL:HDMI21-A50|+SCEN=3 +DMAC_FAULT=50"
)
# EARC_SHARD=i/n: run only every n-th earc_cm run, starting at i (the runs are long; several run_all instances with SKIP_BUILD=1 share one build)
if [ -n "${EARC_SHARD:-}" ]; then
  _n=${EARC_SHARD#*/}; _i=${EARC_SHARD%/*}; _k=0; _new=()
  for _r in "${RUNS[@]}"; do
    case "$_r" in
      earc_cm\|*) if [ $((_k % _n)) -eq "$_i" ]; then _new+=("$_r"); fi; _k=$((_k + 1)) ;;
      *) _new+=("$_r") ;;
    esac
  done
  RUNS=("${_new[@]}")
fi
