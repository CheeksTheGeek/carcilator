#!/bin/bash
# Regenerate golden/<name>.out from the reference Verilator (LC_ALL=C). Paths are stripped so the
# goldens do not depend on the checkout location; the run-time statistics lines are dropped.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
designs=$(cd "$here/../../carc-emit/tests/designs" && pwd)
work=${TMPDIR:-/tmp}/regen_ref.$$
mkdir -p "$work"
trap 'rm -rf "$work"' EXIT
for f in "$designs"/*.sv "$here"/fixtures/*.sv; do
  n=$(basename "$f" .sv)
  [ "$n" = unsupported ] && continue
  dir=$(dirname "$f")
  (cd "$work" && rm -rf "o_$n" && LC_ALL=C /mnt/bulk/carc-ref/install/bin/verilator --binary -Wno-fatal \
     -Mdir "o_$n" "$f" -o sim >"log_$n.txt" 2>&1 || { echo "verilator failed: $n" >&2; cat "log_$n.txt" >&2; exit 1; }
   LC_ALL=C "o_$n/sim" 2>&1 | grep -v '^- S i m u l a t i o n' | grep -v '^- Verilator: ' | sed "s|$dir/||" >"$here/golden/$n.out")
done
