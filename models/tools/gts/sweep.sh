#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep of the GTS shell end-to-end runs: see tools/ftile/sweep.sh (shared). Usage: tools/gts/sweep.sh <scratch dir> <seeds N> [tag ...]
exec "$(dirname "$0")/../ftile/sweep.sh" gts "$@"
