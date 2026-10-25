#!/usr/bin/env bash
# Regenerate the committed before/after dump pairs of lane p2-lower.
#   usage: crates/carc-passes/tests/fixtures/regen.sh   (from the repo root)
# Needs the reference Verilator (`cargo xtask ref-verilator`). Each fixture is
#   fx <pass> <design> <before-stage>[#occ] <after-stage>[#occ] [-- extra verilator args]
# and is written to fixtures/<pass>/<design>[_O0]/{before,after}.tree.
set -euo pipefail
export LC_ALL=C
root=$(git rev-parse --show-toplevel)
fixt=$root/crates/carc-passes/tests/fixtures
work=${TMPDIR:-/tmp}/p2-regen
mkdir -p "$work"

dump() { # design tag extra...
  local design=$1 tag=$2; shift 2
  local out=$work/$tag
  rm -rf "$out"
  (cd "$root" && cargo xtask dump-ref "crates/carc-passes/tests/fixtures/src/$design.sv" -o "$out" -- "$@" >/dev/null)
}

pick() { # dir stage[#occ] -> path
  local dir=$1 spec=$2 stage=${2%%#*} occ=0
  [[ $spec == *#* ]] && occ=${spec##*#}
  ls "$dir"/*.tree | sort | awk -F_ -v s="$stage" '{n=$0; sub(/^.*\/V[^\/]*_[0-9][0-9][0-9]_/,"",n); sub(/\.tree$/,"",n); if (n==s) print $0}' | sed -n "$((occ + 1))p"
}

fx() { # pass design before after [-- extra]
  local pass=$1 design=$2 before=$3 after=$4; shift 4
  [[ ${1:-} == -- ]] && shift
  local tag=$design
  local suffix=""
  if [[ " $* " == *" -O0 "* ]]; then suffix=_O0; tag=${design}_O0; fi
  if [[ " $* " == *" --coverage-toggle "* ]]; then suffix=_cov; tag=${design}_cov; fi
  [[ -n ${ONLY:-} && "$pass/$design$suffix" != $ONLY ]] && return 0
  dump "$design" "$tag" "$@"
  local dst=$fixt/$pass/$design$suffix
  mkdir -p "$dst"
  cp "$(pick "$work/$tag" "$before")" "$dst/before.tree"
  cp "$(pick "$work/$tag" "$after")" "$dst/after.tree"
  echo "$pass/$design$suffix"
}

# shellcheck source=/dev/null
source "$fixt/fixtures.list"
