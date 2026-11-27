#!/bin/bash
# Gen8 verdict check without an oracle (no C reference or golden run exists for Gen8; docs/design/pcie-gen8.md): run each Gen8
# scenario through the b2b harness and check, with exact match counts, the scoreboard verdict and the LTSSM rate prints.
# A Gen8/Gen7 Mixed link that fell to Gen1 would still print PASS, so the "negotiated data rate" lines are the real check.
# Usage: oracle/gen8.sh [scratch dir]     Env: CARGO_TARGET_DIR, CPUS (default 1-2), B2B_TIMEOUT (default 600)
#        oracle/gen8.sh --self-test       proves the check FAILS when given a wrong expectation
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
SELF=0
[ "${1:-}" = "--self-test" ] && { SELF=1; shift; }
SCR=${1:-/mnt/bulk/carc-scratch-models/gen8-verdict}
mkdir -p "$SCR"
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/carc-models}
taskset -c ${CPUS:-1-2} cargo build --release -q -j2 --manifest-path "$HERE/Cargo.toml" -p pcievhost-scenarios --bin b2b || exit 2
B2B="$CARGO_TARGET_DIR/release/b2b"
FAILS=0

# check <scenario> <expected "negotiated data rate" lines, as "0xNN:count ..."> <expected settled rate 0xNN>
check() {
    local s=$1 rates=$2 settled=$3 log="$SCR/$1.log" ok=1
    timeout ${B2B_TIMEOUT:-600} taskset -c ${CPUS:-1-2} "$B2B" "$s" > "$log" 2>&1 || { echo "$s: b2b exit $?"; ok=0; }
    local pass; pass=$(grep -ac "^SCOREBOARD: PASS (${s}:" "$log")
    local fail; fail=$(grep -ac "SCOREBOARD: FAIL\|SCOREBOARD: \*\*\*Error" "$log")
    [ "$pass" = 1 ] && [ "$fail" = 0 ] || { echo "$s: scoreboard pass=$pass fail=$fail (want 1/0)"; ok=0; }
    local total=0 r want got
    for r in $rates; do
        want=${r#*:}; got=$(grep -ac "Recovery: negotiated data rate ${r%:*} (node" "$log"); total=$((total + want))
        [ "$got" = "$want" ] || { echo "$s: 'negotiated data rate ${r%:*}' x$got (want $want)"; ok=0; }
    done
    got=$(grep -ac "Recovery: negotiated data rate" "$log")
    [ "$got" = "$total" ] || { echo "$s: $got negotiated-rate lines in all (want $total)"; ok=0; }
    got=$(grep -ac "settled data rate ${settled} (expect ${settled})" "$log")
    [ "$got" = 1 ] || { echo "$s: 'settled data rate ${settled}' x$got (want 1)"; ok=0; }
    if [ $ok = 1 ]; then echo "PASS $s: rates [$rates] settled $settled; $(grep -a "^SCOREBOARD" "$log")"; else echo "FAIL $s"; FAILS=$((FAILS + 1)); fi
}

if [ $SELF = 1 ]; then
    # Mixed settles at Gen7 (0x3f); asking for 0x37 must be rejected, otherwise this script proves nothing.
    check usercodeGen8Mixed "0x37:2" 0x37 > "$SCR/self.out"
    if [ $FAILS = 1 ]; then echo "self-test OK: a wrong expectation is rejected"; exit 0; fi
    echo "self-test BROKEN: a wrong expectation passed"; cat "$SCR/self.out"; exit 1
fi

check usercodeGen8        "0x37:2"           0x37
check usercodeGen8Pam4    "0x37:2"           0x37
check usercodeGen8Degrade "0x37:2"           0x37
check usercodeGen8DynRate "0x3e:2 0x37:2"    0x37
check usercodeGen8Mixed   "0x3f:2"           0x3f
check usercodeGen7Rate    "0x3f:2"           0x3f
# Gen8 reaches the SI sublayer's PAM4 switch on both nodes in the Pam4 scenario
n=$(grep -ac "Gen8 PHY: SI sublayer switched to PAM4" "$SCR/usercodeGen8Pam4.log")
[ "$n" -ge 2 ] && echo "PASS usercodeGen8Pam4: PAM4 switch printed x$n" || { echo "FAIL usercodeGen8Pam4: PAM4 switch x$n (want >= 2)"; FAILS=$((FAILS + 1)); }
# Degrade: the link trained at x8
n=$(grep -ac "Gen6 link config APPLIED (node [01]): nego width x8 .* rate 0x37" "$SCR/usercodeGen8Degrade.log")
[ "$n" = 2 ] && echo "PASS usercodeGen8Degrade: x8 at 0x37 on both nodes" || { echo "FAIL usercodeGen8Degrade: x8 lines $n (want 2)"; FAILS=$((FAILS + 1)); }
[ $FAILS = 0 ] && echo "GEN8 VERDICT: PASS" || { echo "GEN8 VERDICT: FAIL ($FAILS)"; exit 1; }
