#!/bin/bash
. /mnt/ssd/carc-lanes/v9-c906hot/env.sh
cd $W
exec systemd-run --scope -q --slice=carc-lanes.slice -p MemoryMax=24G -p MemorySwapMax=0 -p OOMPolicy=continue taskset -c 4-7,20-23 "$@"
