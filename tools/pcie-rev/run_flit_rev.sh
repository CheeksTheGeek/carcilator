#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The pcieVhost back-to-back scenarios (oracle/g3.sh: usercode*, run here with the spec physical layer on the lanes) with the lane checkers at a Base
# Specification revision (`b2b_rev --spec-rev R`, docs/ref/pcie-versions.md):
#  * clean runs, each at the revision of its era (Gen3 @3.0, Gen4 @4.0, Gen5 @5.0, Gen6 / Gen6Pam4 / Flit / Gen7 / CrcErr @6.0): both nodes report no violation and
#    the checker decoded something (128b/130b blocks, or 64 GT/s flits);
#  * the fault runs of the Flit environment (b2b `--fault`: node 0's Flit Mode transmitter builds a deliberate defect into a Payload flit): `crc@0`, one TL bit
#    flipped under a consistent FEC (rule PHY6-FLT-01), and `seq0@0`, Flit Sequence Number 0 on a Payload flit (rule PHY6-DLP-02). Both rules exist from Base 6.0
#    (Flit Mode): the run at 6.0 must report the rule's own ID, the runs at 1.0 .. 5.0 must not (the raw findings of the checker still contain it: the run is
#    not clean, the rule just does not exist at the revision). A run counts only when the simulation finished (no timeout).
# Usage: tools/pcie-rev/run_flit_rev.sh <scratch dir>    Env: CPUS (default 1-15,17-31), CARGO_TARGET_DIR, SKIP_BUILD=1.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=${1:?usage: run_flit_rev.sh <scratch dir>}
CPUS=${CPUS:-1-15,17-31}
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/carc-models} CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p "$S"
if [ -z "${SKIP_BUILD:-}" ]; then
  taskset -c "$CPUS" cargo build --release -q -j4 --manifest-path "$HERE/Cargo.toml" -p pcie-rev --example b2b_rev || { echo "FAIL  build of b2b_rev"; exit 1; }
fi
B=$CARGO_TARGET_DIR/release/examples/b2b_rev
[ -d "$S/hex" ] || cp -r /root/lab/pcievhost-oracle/verilog/test/hex "$S/"
cd "$S" || exit 1
fail=0
n=0
# run <log> <rev> <scenario> [b2b options]
run() {
  local log=$1 rev=$2 sc=$3; shift 3
  n=$((n + 1))
  timeout 600 prlimit --as=8589934592 -- taskset -c "$CPUS" "$B" --spec-rev "$rev" "$sc" --spec --check "$@" > "$log" 2>&1
}
finished() { grep -q '^b2b: Finish at edge' "$1"; }
reported() { grep -a "^spec node $2: checker" "$1" | sed -e 's/.*violations \(\[[^]]*\]\).*/\1/'; }   # rule ids reported at the revision
anyrev() { grep -a "^spec node $2: checker" "$1" | sed -e 's/.*found at any revision \(\[[^]]*\]\).*/\1/'; }
decoded() { grep -a "^spec node $2: checker" "$1" | sed -e 's/.*(blocks, flits) (\([0-9]*\), \([0-9]*\)).*/\1 \2/'; }
clean() { # scenario rev
  local sc=$1 rev=$2 ok=1 why=""
  local log="$S/clean.$sc.$rev.log"
  run "$log" "$rev" "$sc"
  finished "$log" || { ok=0; why="no finish"; }
  for k in 0 1; do
    [ "$(reported "$log" $k)" = "[]" ] || { ok=0; why="$why node $k reported $(reported "$log" $k)"; }
    read -r b f <<< "$(decoded "$log" $k)"
    [ $((${b:-0} + ${f:-0})) -gt 0 ] || { ok=0; why="$why node $k decoded nothing"; }
  done
  if [ $ok = 1 ]; then echo "PASS  $sc @ $rev: clean, node 0 decoded $(decoded "$log" 0) (blocks flits)"; else echo "FAIL  $sc @ $rev:$why"; fail=$((fail + 1)); fi
}
fault() { # scenario fault rule
  local sc=$1 f=$2 rule=$3
  for rev in 1.0 2.0 3.0 4.0 5.0 6.0; do
    local ok=1 why=""
    local log="$S/fault.$sc.${f/@/_}.$rev.log"
    run "$log" "$rev" "$sc" --fault "$f"
    finished "$log" || { ok=0; why="no finish"; }
    case "$(anyrev "$log" 0)" in *"\"$rule\""*) ;; *) ok=0; why="$why the checker never saw $rule" ;; esac
    if [ "$rev" = 6.0 ]; then
      case "$(reported "$log" 0)" in *"\"$rule\""*) ;; *) ok=0; why="$why $rule not reported at 6.0: $(reported "$log" 0)" ;; esac
    else
      case "$(reported "$log" 0)" in *"\"$rule\""*) ok=0; why="$why $rule reported at $rev" ;; esac
    fi
    if [ $ok = 1 ]; then echo "PASS  $sc --fault $f @ $rev: $rule $([ "$rev" = 6.0 ] && echo reported || echo "not reported (the rule does not exist at $rev)")"; else echo "FAIL  $sc --fault $f @ $rev:$why"; fail=$((fail + 1)); fi
  done
}
clean usercodeGen3 3.0
clean usercodeGen4 4.0
clean usercodeGen5 5.0
clean usercodeGen6 6.0
clean usercodeGen6Pam4 6.0
clean usercodeFlit 6.0
clean usercodeGen7 6.0
fault usercodeGen6 crc@0 PHY6-FLT-01
fault usercodeGen6 seq0@0 PHY6-DLP-02
fault usercodeGen6Pam4 crc@0 PHY6-FLT-01
[ "$n" -gt 0 ] || { echo "no run executed"; exit 1; }
[ "$fail" = 0 ] && echo "ALL PASS ($n runs)" || echo "$fail FAILURE(S) ($n runs)"
exit "$fail"
