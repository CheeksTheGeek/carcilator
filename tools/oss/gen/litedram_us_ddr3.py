#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate a standalone LiteDRAM core with the UltraScale PHY (USDDRPHY) in DDR3 mode.

`litedram_gen` refuses it: the clock generator of the UltraScale PHY (`LiteDRAMUSDDRPHYCRG`) asserts `memtype in ["DDR4"]`, although the PHY class itself supports DDR3 at 800 .. 1600 MT/s
(`usddrphy.py`: "DDR3: 800, 1066, 1333 and 1600 MT/s"). The CRG does nothing memtype-specific (a power-on-reset counter, an MMCM and the BUFG / BUFGCE_DIV clock tree), so the only change here is
a subclass that shows the CRG a DDR4-tagged copy of the configuration; the PHY, the controller and everything else see `memtype: DDR3`. LiteDRAM is not modified.

Usage (in the venv of tools/oss/litedram_env.sh): litedram_us_ddr3.py <config.yml> <output dir>
"""
import sys

import litedram.gen as g


class _CRG(g.LiteDRAMUSDDRPHYCRG):
    def __init__(self, platform, core_config):
        cc = dict(core_config)
        cc["memtype"] = "DDR4"
        super().__init__(platform, cc)


g.LiteDRAMUSDDRPHYCRG = _CRG
cfg, out = sys.argv[1:3]
sys.argv = ["litedram_gen", cfg, "--name", "litedram_core", "--output-dir", out]
g.main()
