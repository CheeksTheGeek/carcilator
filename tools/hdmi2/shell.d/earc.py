# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Foreign modules of the eARC end-to-end testbenches (crates/hdmi2-carc/src/earc.rs).
MODULES = {
    'hdmi2_earc_tx': ('Hdmi2EarcTx', None,
        {'MIN_COMMAS': 3, 'READ_CDS': 1},
        [('input', 'wake', 1), ('input', 'line', 1), ('output', 'hpd', 1), ('output', 'm_en', 1), ('output', 'm_lvl', 1)]),
    'hdmi2_earc_mon': ('Hdmi2EarcMon', None,
        {'TX_READS_CDS': 1, 'MIN_HB': 3, 'MIN_CDS': 0},
        [('input', 'wake', 1), ('input', 'hpd', 1), ('input', 'm_en', 1), ('input', 'm_lvl', 1), ('input', 's_en', 1), ('input', 's_lvl', 1), ('input', 'done', 1), ('output', 'viol', 32)]),
    'hdmi2_dmac_mon': ('Hdmi2DmacMon', None,
        {'NOMINAL_PS': 100000, 'MIN_BLOCKS': 1, 'MIN_SUBFRAMES': 100},
        [('input', 'dm', 1), ('input', 'done', 1), ('output', 'viol', 32)]),
}
