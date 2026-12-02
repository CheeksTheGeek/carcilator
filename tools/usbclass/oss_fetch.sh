#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Fetch the open-source USB class RTL the end-to-end runs use, at pinned commits, outside the repository (third-party code is never
# committed). Network access happens here and only here; build.sh / run_all.sh verify the pinned SHA and never fetch.
#   ultraembedded/core_usb_cdc   Apache-2.0 CDC-ACM device core (UTMI side, FIFO data side)
# Inspected before use (docs/ref/usbclass/oss-core_usb_cdc.md): the repository's build files (usb_cdc_core.core, .github/workflows,
# data/sky130.tcl) are FuseSoC / OpenLane metadata; none is run. Only src_v/*.v is compiled.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
# shellcheck source=../oss/common.sh
source "$HERE/tools/oss/common.sh"
oss_clone core_usb_cdc https://github.com/ultraembedded/core_usb_cdc d61b43fbd97fcb333fde203d7b885da315e3c2d4
echo "core_usb_cdc at $(git -C "$OSS/core_usb_cdc" rev-parse HEAD)"
