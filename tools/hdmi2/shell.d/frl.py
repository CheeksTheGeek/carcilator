# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The FRL foreign module of crates/hdmi2-carc/src/frl.rs (CLOCKED on the FRL character clock; the lanes are parallel 18 bit words ch0 .. ch3).
MODULES = {
    'hdmi_frl_sink': ('Hdmi2FrlSink', 'clk',
        {'LANES': 4, 'TCLK_PS': 2000, 'SCALE': 1000, 'HACT': 12, 'NLINES': 4, 'ACC_CYC': 12, 'SINK_PASS_MAX': 6, 'SINK_FFE': 0, 'SINK_ENDLESS': 0, 'MIN_LINES': 6},
        [('input', 'clk', 1), ('input', 'rst_n', 1), ('input', 'ch0', 18), ('input', 'ch1', 18), ('input', 'ch2', 18), ('input', 'ch3', 18), ('input', 'tx_valid', 1),
         ('input', 'ltp', 16), ('input', 'ffe', 8), ('input', 'phase', 3), ('input', 'rate', 3), ('input', 'done', 1),
         ('input', 'req', 1), ('input', 'we', 1), ('input', 'addr', 8), ('input', 'wdata', 8), ('output', 'ack', 1), ('output', 'rdata', 8), ('output', 'viol', 32)]),
}
