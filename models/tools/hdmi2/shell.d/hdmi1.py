# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The 1.4 foreign modules of crates/hdmi-carc that the 2.x testbenches reuse (same tables as tools/hdmi/gen_shell.py).
MODULES = {
    'hdmi_cec_node': ('HdmiCecNode', None,
        {'ADDR': 0, 'PHYS': 0, 'DEVTYPE': 0},
        [('input', 'wake', 1), ('input', 'cec', 1), ('output', 'cec_lo', 1)]),
    'hdmi_cec_mon': ('HdmiCecMon', None,
        {'EXPECT_RX': 0, 'EXPECT_FRAMES': 1},
        [('input', 'wake', 1), ('input', 'cec', 1), ('input', 'script_done', 1), ('output', 'viol', 32)]),
}
