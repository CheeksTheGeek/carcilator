# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Foreign module of the ALLM / EMP / VRR / FVA end-to-end testbench (crates/hdmi2-carc/src/ext.rs).
MODULES = {
    'hdmi2_ext_mon': ('Hdmi2ExtMon', 'clk',
        {'REV': 21, 'ALLM': 1, 'FVA': 1, 'VRRMIN': 40, 'VRRMAX': 0, 'CNMVRR': 0, 'CINEMA': 0, 'MDELTA': 0, 'FAPA': 0,
         'H': 32, 'VA': 8, 'VF': 6, 'VS': 2, 'VB': 4, 'PCLK_HZ': 1000000, 'VIC': 16, 'BPS': 0, 'TARGET_PS': 0, 'VENDOR_OUI': 66051, 'FRAMES': 1},
        [('input', 'clk', 1), ('input', 'vact', 1), ('input', 'vs', 1), ('input', 'line_tick', 1), ('input', 'l2a', 16), ('input', 'pkt_vld', 1),
         ('input', 'pkt_sop', 1), ('input', 'pkt_byte', 8), ('input', 'll', 1), ('input', 'done', 1), ('output', 'viol', 32)]),
}
