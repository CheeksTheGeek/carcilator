# usage: rm.sh cfg... (env: OD variant; ONLY_TESTS; CARC_BIN; extra CARC_* env)
source /mnt/ssd/carc-lanes/v8-vx2/env.sh
cd $W
export NATIVE_ONLY=1 SCOPE=carc-lanes.slice CARC=${CARC_BIN:-$L/target/release/carcilator} CPUS=${CPUS:-6-11} SCOPE_MEM=${MEM:-16G} \
  OD_ROOT=$L/od/${OD:-S} OUT=$L/od/${OD:-S}.jsonl CARCILATOR_TARGET_DIR=$L/rtpool-${OD:-S} T_BUILD=10800 CARGO_BUILD_JOBS=6
exec python3 -I tools/bench/rtlmeter_carc.py "$@"
