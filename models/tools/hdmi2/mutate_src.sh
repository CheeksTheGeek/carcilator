#!/usr/bin/env bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Source mutation (tools/mutate/mutate.py) of the HDMI 2.x checkers and models. Complements tools/hdmi2/mutate.sh (limit and rule-off mutants): every emission site of a rule
# (`flag("HDMI2-..")`, `emit(Rule::..)`) gets disable / cond / invert / lit +-1 / cmp / logic mutants, and the model files that have no emission call (the SCDC register file,
# the descrambler, the scrambler, the 4:2:0 mapping) get token mutants over their non-test lines (--region). Each mutant is built and tested in a private copy of the tree
# under `prlimit --as=8589934592` and a timeout; survivors are closed by a cited test or explained in docs/ref/hdmi/mutation2.md.
#
#   tools/hdmi2/mutate_src.sh <out dir> [group ...]      groups: lead (default: link20 scdc descr scramble ycc420 hf_vsdb), frl, ext, earc; no group = all
# Env: CARGO_TARGET_DIR (outside the repository), TMPDIR, MUT_CORES (comma list of core ranges, one per worker; default "23,24,25,26,27,28"), WORKERS (default 6),
#      MUT_TIMEOUT (per mutant, default 1200 s), MUT_ONLY=<previous out.tsv> reruns only its survived / timeout rows.
set -eu
cd "$(dirname "$0")/../.."
OUT=${1:?out dir}
shift || true
GROUPS_WANTED=${*:-lead frl ext earc}
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR outside the repository}"
mkdir -p "$OUT"
S=crates/hdmi/src
# the line number where the unit tests of a file start (token mutants of test code mean nothing)
nontest_end() { local n; n=$(grep -n '^#\[cfg(test)\]' "$S/$1.rs" | head -1 | cut -d: -f1); if [ -n "$n" ]; then echo $((n - 1)); else wc -l < "$S/$1.rs"; fi; }
STAGE1='link20=link20_neg,link20_limits;scdc=scdc_model,scdc_mut,link20_limits,link20_neg;descr=hdmi20_mut2,link20_neg,loopback,link20_limits;scramble=hdmi20_mut2,link20_neg,loopback;ycc420=hdmi20_mut2,ycc420,link20_limits;hf_vsdb=hdmi20_mut2,edid_ddc,link20_limits;frl=frl_neg,frl_scdc;ext=ext_neg;earc=earc_neg,dmac_neg'
run() {  # name files... -- regions...
  local name=$1; shift
  local files=() regions=()
  while [ $# -gt 0 ] && [ "$1" != -- ]; do files+=("$1"); shift; done
  shift || true
  while [ $# -gt 0 ]; do regions+=(--region "$1"); shift; done
  python3 tools/mutate/mutate.py --workers "${WORKERS:-6}" --timeout "${MUT_TIMEOUT:-1200}" --cap-as 8589934592 --pkg hdmi --cargo-args="--release" \
    --stage1 "$STAGE1" --files "${files[@]}" "${regions[@]}" --out "$OUT/$name.tsv" ${MUT_ONLY:+--only "$MUT_ONLY"}
}
export MUT_CORES=${MUT_CORES:-"23,24,25,26,27,28"}
for g in $GROUPS_WANTED; do
  case $g in
    lead)
      run lead "$S/link20.rs" "$S/hf_vsdb.rs" "$S/scdc.rs" "$S/descr.rs" "$S/scramble.rs" "$S/ycc420.rs" -- \
        "$S/scdc.rs:1-$(nontest_end scdc):scdc" "$S/descr.rs:1-$(nontest_end descr):descr" "$S/scramble.rs:1-$(nontest_end scramble):scramble" "$S/ycc420.rs:1-$(nontest_end ycc420):ycc420" ;;
    frl) run frl "$S/frl/check.rs" ;;
    ext) run ext "$S/ext/allm.rs" "$S/ext/emp.rs" "$S/ext/vrr.rs" ;;
    earc) run earc "$S/earc.rs" "$S/earc/dmac.rs" ;;
    *) echo "unknown group $g"; exit 2 ;;
  esac
done
