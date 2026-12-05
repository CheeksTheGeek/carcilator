#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Mutation of the xSPI model, two parts:
#   (1) limit offsets: every timing limit of crates/xspi/src/timing.rs (XSPI_MUTATE=<name>:<+1|-1> under the `mutation` feature) is moved by one
#       picosecond; the whole test suite must fail (killed); a limit the suite never applied is `na`, one that survives is listed in the report.
#   (2) source mutants of the checker and the SFDP validator: tools/mutate/mutate.py (disable / condition / guard / literal / comparison / logic).
# Usage: tools/xspi/mutate.sh limits <out.tsv>          part 1
#        tools/xspi/mutate.sh source <out.tsv> [workers]   part 2 (long)
# Env: CARGO_TARGET_DIR (outside the repository), TMPDIR, CPUS for part 1 (default 1-7,17-23).
set -u
cd "$(dirname "$0")/../.."
MODE=${1:?limits|source}; OUT=${2:?out file}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
case "$MODE" in
limits)
  CPUS=${CPUS:-1-7,17-23}
  declare -a BIN
  while read -r path; do BIN+=("$path"); done < <(cargo test -p xspi --release --features mutation --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p')
  [ "${#BIN[@]}" -ge 5 ] || { echo "no test binaries"; exit 1; }
  : > "$OUT"
  for n in tPERIOD tCKDCD tCKMPW tISUddr tIHddr tDSDCD tDSMPW tRQ tRQH tCKLCSL tCSLCKH tCKLCSH tCSHCKH tDSLCSH tCSHDST tCSLDSL tDSTCSL; do
    for d in +1 -1; do
      mark=$OUT.mark; rm -f "$mark"; killed=""
      for b in "${BIN[@]}"; do
        if ! XSPI_MUTATE="$n:$d" XSPI_MUTATE_MARK="$mark" prlimit --as=8589934592 -- timeout 600 taskset -c "$CPUS" "$b" --test-threads=1 > "$OUT.log" 2>&1; then
          killed="$killed $(basename "$b" | sed 's/-.*//')"
        fi
      done
      if [ -n "$killed" ]; then st=killed; elif [ -e "$mark" ]; then st=survived; else st=na; fi
      echo -e "$n\t$d\t$st\t$killed" | tee -a "$OUT"
    done
  done
  ;;
source)
  W=${3:-6}
  exec python3 tools/mutate/mutate.py --pkg xspi --files crates/xspi/src/checker.rs crates/xspi/src/sfdp.rs --out "$OUT" --workers "$W" --timeout 300 --cap-as 8589934592
  ;;
*) echo "usage: mutate.sh limits|source <out.tsv>"; exit 2 ;;
esac
