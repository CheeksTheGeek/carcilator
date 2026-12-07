#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The licence boundary: no GPL-3.0-or-later crate of this repository depends (normal, dev or build dependency, directly or transitively) on a proprietary one, and
# LICENSE.md lists exactly the crates whose manifests say GPL-3.0-or-later (the pending usb3-pipe entry is a note, not a failure).
# Runs the gate on the tree, then its self-test (a deliberately injected GPL -> proprietary edge and three LICENSE.md variants must be told apart).
# Usage: tools/license/test.sh
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
rc=0
python3 -I "$HERE/tools/pipe/license_gate.py" || rc=1
out=$(python3 -I "$HERE/tools/pipe/license_gate.py" --selftest 2>&1) || rc=1
echo "$out" | grep -E '^selftest'
[ "$rc" = 0 ] && echo "license test: PASS" || echo "license test: FAIL"
exit $rc
