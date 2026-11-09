#!/bin/bash
# usage: judge.sh <interp|native> <probe.sv>
# Runs the probe; prints "<mode> <probe> PASS|FAIL|UNSUP <expected line>" per golden line. A compile error on a single-line
# CHK(...) statement drops that line (verdict UNSUP, with the diagnostic) and the probe is re-run, up to 60 times.
. "$(dirname "$0")/env.sh"
exec python3 "$(dirname "$0")/judge.py" "$@"
