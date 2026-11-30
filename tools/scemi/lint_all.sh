#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# `scemi-lint` over the function-based example (clean: no violation) and over the bad twins of rtl/scemi/lint_bad (each shows exactly
# its own rule). Needs CARGO_TARGET_DIR outside the repository. Prints one line per check and ALL OK / FAILURES.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
export PATH=/root/.cargo/bin:$PATH
CPUS=${CPUS:-1-15,17-31}
cd "$HERE" && taskset -c "$CPUS" cargo build -j4 --release -p scemi --bin scemi-lint >/dev/null 2>&1 || { echo "BUILD FAILED scemi-lint"; exit 1; }
LINT="$CARGO_TARGET_DIR/release/scemi-lint"
R="$HERE/rtl/scemi"
fail=0
check() { # name expected-ids command...
  local name=$1 want=$2; shift 2
  local out ids
  out=$("$@" 2>&1)
  ids=$(grep "^SCEMI VIOLATION " <<<"$out" | sed 's/^SCEMI VIOLATION \(SCEMI-[A-Z0-9-]*\).*/\1/' | sort -u | paste -sd, -)
  if [ "$ids" = "$want" ]; then echo "[lint $name] OK ids=[$ids]"; else echo "[lint $name] BAD want=[$want] got=[$ids]"; fail=1; fi
}
check clean_decls "" "$LINT" "$R/func_xactor.sv"
check chandle_outside_hvl SCEMI-F-TYPE "$LINT" "$R/func_hvl.sv"
check clean_pair "" "$LINT" --pair "$R/func_xactor.sv" "$R/func_hvl.sv"
check type SCEMI-F-TYPE "$LINT" "$R/lint_bad/bad_type.sv"
check str_export SCEMI-F-STR-DIR "$LINT" "$R/lint_bad/bad_str_export.sv"
check pair_name SCEMI-F-PAIR-NAME "$LINT" --pair "$R/lint_bad/bad_pair_name_hdl.sv" "$R/lint_bad/bad_pair_name_hvl.sv"
check pair_ret SCEMI-F-PAIR-RET "$LINT" --pair "$R/lint_bad/bad_pair_ret_hdl.sv" "$R/lint_bad/bad_pair_ret_hvl.sv"
check pair_args SCEMI-F-PAIR-ARGS "$LINT" --pair "$R/lint_bad/bad_pair_args_hdl.sv" "$R/lint_bad/bad_pair_args_hvl.sv"
check func_only SCEMI-F-FUNC-ONLY "$LINT" --pair "$R/lint_bad/bad_func_only_hdl.sv" "$R/lint_bad/bad_func_only_hvl.sv"
if [ $fail -eq 0 ]; then echo "LINT ALL OK"; else echo "LINT FAILURES"; fi
exit $fail
