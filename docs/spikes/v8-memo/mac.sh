# usage: mac.sh TAG BIN [env assignments...]  builds red/mac16/nat_TAG
. /mnt/ssd/carc-lanes/v8-memo/env.sh
export LC_ALL=C CARCILATOR_CODEGEN=native-only
TAG=$1; BIN=$2; shift 2
cd $L/red/mac16; rm -rf nat_$TAG
env "$@" CARCILATOR_TARGET_DIR=$L/rtpool-mac $SR taskset -c 23-31 $BIN --binary --Mdir nat_$TAG --main --timing -Wno-fatal --top-module tb -DNCYC=2000 -DNI=2 -DEVERY=1 $(cat args.txt) > nat_$TAG.log 2>&1
echo built $TAG $?
