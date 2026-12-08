#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate the link training program shared by the Rust PHY model (crates/ucie/src/seq_table.rs) and the SystemVerilog reference die (rtl/ucie_ref/ucie_seq.svh).

The program is the sequence of request messages one module sends after SBINIT, in the order of UCIe 4.0 section 4.5.3.3 (MBINIT) and 4.5.3.4 (MBTRAIN), with the action
each side performs when the response arrives. The checker (crates/ucie/src/chk.rs) does not use this table: it has its own transition rules.

Usage: gen_seq.py [--check]
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, '..', '..'))
sys.path.insert(0, HERE)
import gen_msgs  # noqa: E402

# LTSM state codes (also the `mon_state` monitor value of the reference die)
STATES = [('RESET', 0x00), ('SBINIT', 0x10), ('MBINIT_PARAM', 0x20), ('MBINIT_CAL', 0x21), ('MBINIT_REPAIRCLK', 0x22), ('MBINIT_REPAIRVAL', 0x23),
          ('MBINIT_REVERSALMB', 0x24), ('MBINIT_REPAIRMB', 0x25),
          ('MBTRAIN_VALVREF', 0x30), ('MBTRAIN_DATAVREF', 0x31), ('MBTRAIN_SPEEDIDLE', 0x32), ('MBTRAIN_TXSELFCAL', 0x33), ('MBTRAIN_RXCLKCAL', 0x34),
          ('MBTRAIN_VALTRAINCENTER', 0x35), ('MBTRAIN_VALTRAINVREF', 0x36), ('MBTRAIN_DATATRAINCENTER1', 0x37), ('MBTRAIN_DATATRAINVREF', 0x38),
          ('MBTRAIN_RXDESKEW', 0x39), ('MBTRAIN_DATATRAINCENTER2', 0x3A), ('MBTRAIN_LINKSPEED', 0x3B), ('MBTRAIN_REPAIR', 0x3C),
          ('LINKINIT', 0x40), ('ACTIVE', 0x50), ('PHYRETRAIN', 0x60), ('TRAINERROR', 0x70), ('L1', 0x80), ('L2', 0x81)]
SC = dict(STATES)

# post actions: what the sender does after the response to the request arrives
POST = ['NONE', 'CLK_PAT', 'VAL_PAT', 'ID_PAT', 'LFSR_PAT', 'PARAM', 'CLK_CHECK', 'VAL_CHECK', 'REV_DECIDE', 'RMB_RESULT', 'RMB_DECIDE', 'DEGRADE', 'SPEED',
        'LS_RESULT', 'LS_DECIDE', 'APPLY_DONE', 'EXIT_REPAIR', 'RESULT', 'CLK_APPLY', 'CLK_CHK_PAT', 'CLK_CHK_RES', 'VAL_APPLY']
PC = {n: i for i, n in enumerate(POST)}


def d2c(state, post_after_clear, post_after_results, post_after_end='NONE', point=True):
    """Transmitter-initiated Data-to-Clock point test (4.5.1.1): start, clear errors (then the pattern), results, end."""
    return [(state, 'Start Tx Init D to C point test req', 'NONE', None),
            (state, 'LFSR_clear_error req', post_after_clear, None),
            (state, 'Tx Init D to C results req', post_after_results, None),
            (state, 'End Tx Init D to C point test req', post_after_end, None)]


# (state, request name, post action, label)
PROG = []
PROG += [('MBINIT_PARAM', 'MBINIT.PARAM configuration req', 'PARAM', None), ('MBINIT_PARAM', 'MBINIT.PARAM SBFE req', 'NONE', 'SBFE')]
PROG += [('MBINIT_CAL', 'MBINIT.CAL Done req', 'NONE', None)]
# Standard Package: init, result, done. Advanced Package (4.5.3.3.3, 4.5.3.3.4): the init / result pair is repeated for every pattern round (labels CLK_INIT, VAL_INIT), then
# apply repair, the check repair rounds (CLK_CHK) and done.
PROG += [('MBINIT_REPAIRCLK', 'MBINIT.REPAIRCLK init req', 'CLK_PAT', 'CLK_INIT'), ('MBINIT_REPAIRCLK', 'MBINIT.REPAIRCLK result req', 'CLK_CHECK', None),
         ('MBINIT_REPAIRCLK', 'MBINIT.REPAIRCLK apply repair req', 'CLK_APPLY', 'CLK_APPLY'),
         ('MBINIT_REPAIRCLK', 'MBINIT.REPAIRCLK check repair init req', 'CLK_CHK_PAT', 'CLK_CHK'), ('MBINIT_REPAIRCLK', 'MBINIT.REPAIRCLK check results req', 'CLK_CHK_RES', None),
         ('MBINIT_REPAIRCLK', 'MBINIT.REPAIRCLK done req', 'NONE', 'CLK_DONE')]
PROG += [('MBINIT_REPAIRVAL', 'MBINIT.REPAIRVAL init req', 'VAL_PAT', 'VAL_INIT'), ('MBINIT_REPAIRVAL', 'MBINIT.REPAIRVAL result req', 'VAL_CHECK', None),
         ('MBINIT_REPAIRVAL', 'MBINIT.REPAIRVAL apply repair req', 'VAL_APPLY', 'VAL_APPLY'),
         ('MBINIT_REPAIRVAL', 'MBINIT.REPAIRVAL done req', 'NONE', 'VAL_DONE')]
PROG += [('MBINIT_REVERSALMB', 'MBINIT.REVERSALMB init req', 'NONE', None), ('MBINIT_REVERSALMB', 'MBINIT.REVERSALMB clear error req', 'ID_PAT', 'REV_TEST'),
         ('MBINIT_REVERSALMB', 'MBINIT.REVERSALMB result req', 'REV_DECIDE', None), ('MBINIT_REVERSALMB', 'MBINIT.REVERSALMB done req', 'NONE', 'REV_DONE')]
PROG += [('MBINIT_REPAIRMB', 'MBINIT.REPAIRMB start req', 'NONE', None)]
PROG += [('MBINIT_REPAIRMB', 'Start Tx Init D to C point test req', 'NONE', 'RMB_TEST'), ('MBINIT_REPAIRMB', 'LFSR_clear_error req', 'ID_PAT', None),
         ('MBINIT_REPAIRMB', 'Tx Init D to C results req', 'RMB_RESULT', None), ('MBINIT_REPAIRMB', 'End Tx Init D to C point test req', 'RMB_DECIDE', None),
         ('MBINIT_REPAIRMB', 'MBINIT.REPAIRMB apply degrade req', 'DEGRADE', 'RMB_DEGRADE'), ('MBINIT_REPAIRMB', 'MBINIT.REPAIRMB Apply repair req', 'APPLY_DONE', 'RMB_REPAIR'),
         ('MBINIT_REPAIRMB', 'MBINIT.REPAIRMB end req', 'NONE', 'RMB_END')]
PROG += [('MBTRAIN_VALVREF', 'MBTRAIN.VALVREF start req', 'NONE', None), ('MBTRAIN_VALVREF', 'MBTRAIN.VALVREF end req', 'NONE', None),
         ('MBTRAIN_DATAVREF', 'MBTRAIN.DATAVREF start req', 'NONE', 'MBT_START'), ('MBTRAIN_DATAVREF', 'MBTRAIN.DATAVREF end req', 'NONE', None),
         ('MBTRAIN_SPEEDIDLE', 'MBTRAIN.SPEEDIDLE done req', 'SPEED', 'SPEEDIDLE'),
         ('MBTRAIN_TXSELFCAL', 'MBTRAIN.TXSELFCAL Done req', 'NONE', 'TXSELFCAL'),
         ('MBTRAIN_RXCLKCAL', 'MBTRAIN.RXCLKCAL start req', 'NONE', 'RXCLKCAL'), ('MBTRAIN_RXCLKCAL', 'MBTRAIN.RXCLKCAL done req', 'NONE', None),
         ('MBTRAIN_VALTRAINCENTER', 'MBTRAIN.VALTRAINCENTER start req', 'NONE', None), ('MBTRAIN_VALTRAINCENTER', 'MBTRAIN.VALTRAINCENTER done req', 'NONE', None),
         ('MBTRAIN_VALTRAINVREF', 'MBTRAIN.VALTRAINVREF start req', 'NONE', None), ('MBTRAIN_VALTRAINVREF', 'MBTRAIN.VALTRAINVREF done req', 'NONE', None),
         ('MBTRAIN_DATATRAINCENTER1', 'MBTRAIN.DATATRAINCENTER1 start req', 'NONE', None)]
PROG += d2c('MBTRAIN_DATATRAINCENTER1', 'LFSR_PAT', 'RESULT')
PROG += [('MBTRAIN_DATATRAINCENTER1', 'MBTRAIN.DATATRAINCENTER1 end req', 'NONE', None),
         ('MBTRAIN_DATATRAINVREF', 'MBTRAIN.DATATRAINVREF start req', 'NONE', None), ('MBTRAIN_DATATRAINVREF', 'MBTRAIN.DATATRAINVREF end req', 'NONE', None),
         ('MBTRAIN_RXDESKEW', 'MBTRAIN.RXDESKEW start req', 'NONE', None), ('MBTRAIN_RXDESKEW', 'MBTRAIN.RXDESKEW end req', 'NONE', None),
         ('MBTRAIN_DATATRAINCENTER2', 'MBTRAIN.DATATRAINCENTER2 start req', 'NONE', None)]
PROG += d2c('MBTRAIN_DATATRAINCENTER2', 'LFSR_PAT', 'RESULT')
PROG += [('MBTRAIN_DATATRAINCENTER2', 'MBTRAIN.DATATRAINCENTER2 end req', 'NONE', None),
         ('MBTRAIN_LINKSPEED', 'MBTRAIN.LINKSPEED start req', 'NONE', 'LINKSPEED')]
PROG += [('MBTRAIN_LINKSPEED', 'Start Tx Init D to C point test req', 'NONE', None), ('MBTRAIN_LINKSPEED', 'LFSR_clear_error req', 'LFSR_PAT', None),
         ('MBTRAIN_LINKSPEED', 'Tx Init D to C results req', 'LS_RESULT', None), ('MBTRAIN_LINKSPEED', 'End Tx Init D to C point test req', 'LS_DECIDE', None),
         ('MBTRAIN_LINKSPEED', 'MBTRAIN.LINKSPEED done req', 'NONE', 'LS_DONE')]
PROG += [('MBTRAIN_REPAIR', 'MBTRAIN.REPAIR init req', 'NONE', 'REPAIR'), ('MBTRAIN_REPAIR', 'MBTRAIN.REPAIR Apply degrade req', 'DEGRADE', None),
         ('MBTRAIN_REPAIR', 'MBTRAIN.REPAIR Apply repair req', 'APPLY_DONE', None), ('MBTRAIN_REPAIR', 'MBTRAIN.REPAIR end req', 'EXIT_REPAIR', 'REPAIR_END')]
PROG += [('MBTRAIN_LINKSPEED', 'MBTRAIN.LINKSPEED error req', 'NONE', 'LS_ERROR'), ('MBTRAIN_LINKSPEED', 'MBTRAIN.LINKSPEED exit to repair req', 'NONE', 'LS_TO_REPAIR'),
         ('MBTRAIN_LINKSPEED', 'MBTRAIN.LINKSPEED exit to speed degrade req', 'NONE', 'LS_TO_DEGRADE')]


def msgrow(name):
    for n, c, s, d in gen_msgs.ROWS:
        if n == name:
            return c, s, d
    raise SystemExit(f'gen_seq.py: no message `{name}` in gen_msgs.py')


def render_rs():
    o = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '// Generated by tools/ucie/gen_seq.py; do not edit.', '', '/// LTSM state codes (also the `mon_state` of the reference die).']
    for n, v in STATES:
        o.append(f'pub const S_{n}: u8 = 0x{v:02X};')
    o += ['', '/// Post actions.']
    for i, n in enumerate(POST):
        o.append(f'pub const P_{n}: u8 = {i};')
    labels = []
    for _, _, _, l in PROG:
        if l and l not in labels:
            labels.append(l)
    o += ['', '/// Program labels (indices of `PROGRAM`).']
    for l in labels:
        idx = [i for i, e in enumerate(PROG) if e[3] == l][0]
        o.append(f'pub const L_{l}: usize = {idx};')
    o += ['', '/// One step of the training program: the state, the request message (name), the post action.', 'pub struct Step { pub state: u8, pub req: &\'static str, pub post: u8 }', '',
          'pub const PROGRAM: &[Step] = &[']
    for st, name, post, _ in PROG:
        o.append(f'    Step {{ state: S_{st}, req: "{name}", post: P_{post} }},')
    o.append('];')
    return '\n'.join(o) + '\n'


def owner_of(name):
    head = name.split(' ')[0]
    m = {'SBINIT': 'SBINIT', 'MBINIT.PARAM': 'MBINIT_PARAM', 'MBINIT.CAL': 'MBINIT_CAL', 'MBINIT.REPAIRCLK': 'MBINIT_REPAIRCLK', 'MBINIT.REPAIRVAL': 'MBINIT_REPAIRVAL',
         'MBINIT.REVERSALMB': 'MBINIT_REVERSALMB', 'MBINIT.REPAIRMB': 'MBINIT_REPAIRMB'}
    if head in m:
        return m[head]
    if head.startswith('MBTRAIN.'):
        return 'MBTRAIN_' + head.split('.')[1]
    return None


FINALS = {'SBINIT': 'SBINIT done req', 'MBINIT_PARAM': 'MBINIT.PARAM configuration req', 'MBINIT_CAL': 'MBINIT.CAL Done req', 'MBINIT_REPAIRCLK': 'MBINIT.REPAIRCLK done req',
          'MBINIT_REPAIRVAL': 'MBINIT.REPAIRVAL done req', 'MBINIT_REVERSALMB': 'MBINIT.REVERSALMB done req', 'MBINIT_REPAIRMB': 'MBINIT.REPAIRMB end req',
          'MBTRAIN_VALVREF': 'MBTRAIN.VALVREF end req', 'MBTRAIN_DATAVREF': 'MBTRAIN.DATAVREF end req', 'MBTRAIN_SPEEDIDLE': 'MBTRAIN.SPEEDIDLE done req',
          'MBTRAIN_TXSELFCAL': 'MBTRAIN.TXSELFCAL Done req', 'MBTRAIN_RXCLKCAL': 'MBTRAIN.RXCLKCAL done req', 'MBTRAIN_VALTRAINCENTER': 'MBTRAIN.VALTRAINCENTER done req',
          'MBTRAIN_VALTRAINVREF': 'MBTRAIN.VALTRAINVREF done req', 'MBTRAIN_DATATRAINCENTER1': 'MBTRAIN.DATATRAINCENTER1 end req',
          'MBTRAIN_DATATRAINVREF': 'MBTRAIN.DATATRAINVREF end req', 'MBTRAIN_RXDESKEW': 'MBTRAIN.RXDESKEW end req', 'MBTRAIN_DATATRAINCENTER2': 'MBTRAIN.DATATRAINCENTER2 end req',
          'MBTRAIN_LINKSPEED': 'MBTRAIN.LINKSPEED done req', 'MBTRAIN_REPAIR': 'MBTRAIN.REPAIR end req'}


def render_sv():
    o = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.', '// Generated by tools/ucie/gen_seq.py; do not edit.']
    for n, v in STATES:
        o.append(f'localparam [7:0] S_{n} = 8\'h{v:02X};')
    for i, n in enumerate(POST):
        o.append(f'localparam [4:0] P_{n} = 5\'d{i};')
    labels = []
    for _, _, _, l in PROG:
        if l and l not in labels:
            labels.append(l)
    for l in labels:
        idx = [i for i, e in enumerate(PROG) if e[3] == l][0]
        o.append(f'localparam integer L_{l} = {idx};')
    o.append(f'localparam integer PROG_LEN = {len(PROG)};')
    # owner state of a training message (0 = Data-to-Clock test message, belongs to the sender's state; FF = not a training message)
    o.append("function automatic [7:0] own(input [7:0] code, input [7:0] sub);")
    o.append("  case ({code, sub})")
    seen = set()
    for n, c, s, d in gen_msgs.ROWS:
        ow = owner_of(n)
        if c in (0x85, 0x8A, 0x81):
            ow_s = "8'h00"
        elif ow:
            ow_s = 'S_' + ow
        else:
            continue
        if (c, s) in seen:
            continue
        seen.add((c, s))
        o.append(f"    16'h{c:02X}{s:02X}: own = {ow_s};")
    o.append("    default: own = 8'hFF;")
    o.append("  endcase")
    o.append("endfunction")
    # the final request of a state, as {code, sub}
    o.append("function automatic [15:0] final_of(input [7:0] st);")
    o.append("  case (st)")
    for st, name in FINALS.items():
        c, s, d = msgrow(name)
        o.append(f"    S_{st}: final_of = 16'h{c:02X}{s:02X};")
    o.append("    default: final_of = 16'h0000;")
    o.append("  endcase")
    o.append("endfunction")
    o.append('// {state, msgcode, msgsubcode, has_data, post}')
    o.append('function automatic [29:0] prog(input integer pc);')
    o.append('  case (pc)')
    for i, (st, name, post, _) in enumerate(PROG):
        c, s, d = msgrow(name)
        o.append(f"    {i}: prog = {{S_{st}, 8'h{c:02X}, 8'h{s:02X}, 1'b{d}, 5'd{PC[post]}}};".replace('{S_', '{S_'))
    o.append("    default: prog = 30'd0;")
    o.append('  endcase')
    o.append('endfunction')
    return '\n'.join(o) + '\n'


def main():
    rs, sv = render_rs(), render_sv()
    fr, fs = os.path.join(ROOT, 'crates/ucie/src/seq_table.rs'), os.path.join(ROOT, 'rtl/ucie_ref/ucie_seq.svh')
    if '--check' in sys.argv:
        return 0 if open(fr).read() == rs and open(fs).read() == sv else 1
    open(fr, 'w').write(rs)
    open(fs, 'w').write(sv)
    print(f'{len(PROG)} program steps, {len(STATES)} states')
    return 0


if __name__ == '__main__':
    sys.exit(main())
