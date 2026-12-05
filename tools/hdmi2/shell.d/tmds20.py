# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Foreign modules of the HDMI 2.0 TMDS end-to-end (crates/hdmi2-carc/src/tmds20.rs).
P = {'HF': 1, 'SCDC': 1, 'RRCAP': 0, 'MAXRATE': 0, 'LTE': 1, 'TMDS_PS': 40000, 'DEPTH': 24, 'Y420': 0, 'DC420': 2}
MODULES = {
    'hdmi2_ddc_sink': ('Hdmi2DdcSink', None,
        dict(P, PHYS=4096, HPD_DELAY_PS=200000000),
        [('input', 'wake', 1), ('input', 'scl', 1), ('input', 'sda', 1), ('input', 'p5v', 1), ('input', 'tmds_pin', 1),
         ('output', 'scl_lo', 1), ('output', 'sda_lo', 1), ('output', 'hpd', 1), ('output', 'viol', 32)]),
    'hdmi2_link_sink': ('Hdmi2LinkSink', 'char_clk',
        dict(P, SCR=1, RATIO40=0, FRAMES=6, HACT=32, VACT=8, PR=0),
        [('input', 'char_clk', 1), ('input', 'ch0', 10), ('input', 'ch1', 10), ('input', 'ch2', 10), ('input', 'done_in', 1),
         ('output', 'viol', 32), ('output', 'frames', 32)]),
}
