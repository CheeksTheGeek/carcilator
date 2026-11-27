#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# End-to-end D8 check: a Linux guest (tools/guest/mkinitrd.sh) under QEMU's vfio-user-pci client maps BAR0 of the device
# served by <server cmd> (default: the vfio-user crate's reference endpoint) and runs bar_test on it.
# Usage: tools/guest/run_bar_test.sh [work dir] [-- server cmd ... (gets the socket path appended)]
# Env: CARC_TEST (the guest test and its module parameters), QEMU_TIMEOUT, SOCK_WAIT (seconds to wait for the server's socket;
#      a simulation binds it at time 0, so the default 5 is enough), QEMU_DELAY (seconds to wait after the socket appears before
#      starting QEMU: 0 connects while the simulated link still trains, a larger value lets the simulation finish link-up and
#      enumeration and sit idle first), SERVER_GRACE (seconds to let the server print its verdict after the guest is done).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
G=${1:-/mnt/bulk/carc-scratch-models/guest}; shift || true
[ "${1:-}" = "--" ] && shift
export PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/carc-models}
[ -f $G/initrd.cpio.gz ] || "$HERE/tools/guest/mkinitrd.sh" $G
if [ $# -eq 0 ]; then
  cargo build --release -q -p vfio-user --example ref_endpoint --manifest-path "$HERE/Cargo.toml"
  set -- $CARGO_TARGET_DIR/release/examples/ref_endpoint
fi
S=$G/dev.sock; rm -f $S
"$@" $S > $G/server.log 2>&1 & SP=$!
for i in $(seq $((${SOCK_WAIT:-5} * 10))); do [ -S $S ] && break; sleep 0.1; done  # (SOCK_WAIT seconds)
[ -S $S ] || { echo "GUEST: FAIL (the server did not bind $S in ${SOCK_WAIT:-5} s; see $G/server.log)"; kill $SP 2>/dev/null; exit 1; }
sleep ${QEMU_DELAY:-0}
timeout ${QEMU_TIMEOUT:-300} qemu-system-x86_64 -machine q35,accel=tcg,memory-backend=mem \
  -object memory-backend-memfd,id=mem,size=512M,share=on -m 512 -nographic -nodefaults -serial stdio -no-reboot \
  -kernel $G/vmlinuz -initrd $G/initrd.cpio.gz \
  -append "console=ttyS0 quiet printk.time=0 loglevel=6 carc_test=\"${CARC_TEST:-bar_test 1234 5678 0 4096}\"" \
  ${QEMU_EXTRA:-} -device "{\"driver\":\"vfio-user-pci\",\"socket\":{\"type\":\"unix\",\"path\":\"$S\"}}" > $G/guest.log 2>&1 || true
for i in $(seq $((${SERVER_GRACE:-0} * 10))); do kill -0 $SP 2>/dev/null || break; sleep 0.1; done  # (a simulation prints its verdict on disconnect)
kill $SP 2>/dev/null || true
grep -a "^GUEST: \(PASS\|FAIL\)" $G/guest.log || { echo "GUEST: FAIL (no result line; see $G/guest.log)"; exit 1; }
grep -aq "^GUEST: PASS" $G/guest.log
