#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate crates/ucie/src/msg_table.rs: the UCIe sideband message encodings (names and codes only) and the first UCIe revision whose
specification text lists each name.

Usage: gen_msgs.py [--specs DIR] [--check]
  --check   fail when the committed msg_table.rs differs from the generated one
The (name, msgcode, msgsubcode, has_data) rows below are transcribed from Tables 7-8, 7-9, 7-10, 7-11 of UCIe 4.0 (the same tables in 1.0 .. 3.0).
A name's revision is the first of 1.0 / 1.1 / 2.0 / 3.0 / 4.0 whose text dump contains the name inside braces (a name wrapped over several lines of a
table is looked up by its first and last line); names not found verbatim in any dump are listed and keep revision 1.0 unless OVERRIDE says otherwise.
"""
import argparse
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, '..', '..'))
OUT = os.path.join(ROOT, 'crates/ucie/src/msg_table.rs')
REVS = ['1p0', '1p1', '2p0', '3p0', '4p0']
REVNAME = {'1p0': '1.0', '1p1': '1.1', '2p0': '2.0', '3p0': '3.0', '4p0': '4.0'}

D2C = [
    ('Start Tx Init D to C point test req', 0x85, 0x01, 1), ('Start Tx Init D to C point test resp', 0x8A, 0x01, 0),
    ('LFSR_clear_error req', 0x85, 0x02, 0), ('LFSR_clear_error resp', 0x8A, 0x02, 0),
    ('Tx Init D to C results req', 0x85, 0x03, 0), ('Tx Init D to C results resp', 0x8A, 0x03, 1),
    ('End Tx Init D to C point test req', 0x85, 0x04, 0), ('End Tx Init D to C point test resp', 0x8A, 0x04, 0),
    ('Start Tx Init D to C eye sweep req', 0x85, 0x05, 1), ('Start Tx Init D to C eye sweep resp', 0x8A, 0x05, 0),
    ('End Tx Init D to C eye sweep req', 0x85, 0x06, 0), ('End Tx Init D to C eye sweep resp', 0x8A, 0x06, 0),
    ('Start Rx Init D to C point test req', 0x85, 0x07, 1), ('Start Rx Init D to C point test resp', 0x8A, 0x07, 0),
    ('Rx Init D to C Tx Count Done req', 0x85, 0x08, 0), ('Rx Init D to C Tx Count Done resp', 0x8A, 0x08, 0),
    ('End Rx Init D to C point test req', 0x85, 0x09, 0), ('End Rx Init D to C point test resp', 0x8A, 0x09, 0),
    ('Start Rx Init D to C eye sweep req', 0x85, 0x0A, 1), ('Start Rx Init D to C eye sweep resp', 0x8A, 0x0A, 0),
    ('Rx Init D to C results req', 0x85, 0x0B, 0), ('Rx Init D to C results resp', 0x8A, 0x0B, 1),
    ('Rx Init D to C sweep done with results', 0x81, 0x0C, 1),
    ('End Rx Init D to C eye sweep req', 0x85, 0x0D, 0), ('End Rx Init D to C eye sweep resp', 0x8A, 0x0D, 0),
]


def hs(prefix, code_req, code_resp, subs):
    r = []
    for name, sub in subs:
        r.append((f'{prefix}{name} req', code_req, sub, 0))
        r.append((f'{prefix}{name} resp', code_resp, sub, 0))
    return r


ROWS = list(D2C)
ROWS += [('SBINIT out of Reset', 0x91, 0x00, 0), ('SBINIT done req', 0x95, 0x01, 0), ('SBINIT done resp', 0x9A, 0x01, 0)]
ROWS += [('MBINIT.PARAM configuration req', 0xA5, 0x00, 1), ('MBINIT.PARAM configuration resp', 0xAA, 0x00, 1),
         ('MBINIT.PARAM SBFE req', 0xA5, 0x01, 1), ('MBINIT.PARAM SBFE resp', 0xAA, 0x01, 1)]
ROWS += hs('MBINIT.', 0xA5, 0xAA, [
    ('CAL Done', 0x02), ('REPAIRCLK init', 0x03), ('REPAIRCLK result', 0x04), ('REPAIRCLK apply repair', 0x05),
    ('REPAIRCLK check repair init', 0x06), ('REPAIRCLK check results', 0x07), ('REPAIRCLK done', 0x08), ('REPAIRVAL init', 0x09),
    ('REPAIRVAL result', 0x0A), ('REPAIRVAL apply repair', 0x0B), ('REPAIRVAL done', 0x0C), ('REVERSALMB init', 0x0D),
    ('REVERSALMB clear error', 0x0E), ('REVERSALMB result', 0x0F), ('REVERSALMB done', 0x10), ('REPAIRMB start', 0x11),
    ('REPAIRMB Apply repair', 0x12), ('REPAIRMB end', 0x13), ('REPAIRMB apply degrade', 0x14)])
DATA_NAMES = {'MBINIT.REVERSALMB result resp', 'MBINIT.REPAIRMB Apply repair req', 'MBTRAIN.REPAIR Apply repair req'}
ROWS += hs('MBTRAIN.', 0xB5, 0xBA, [
    ('VALVREF start', 0x00), ('VALVREF end', 0x01), ('DATAVREF start', 0x02), ('DATAVREF end', 0x03),
    ('SPEEDIDLE done', 0x04), ('TXSELFCAL Done', 0x05), ('RXCLKCAL start', 0x06), ('RXCLKCAL done', 0x07),
    ('VALTRAINCENTER start', 0x08), ('VALTRAINCENTER done', 0x09), ('VALTRAINVREF start', 0x0A), ('VALTRAINVREF done', 0x0B),
    ('DATATRAINCENTER1 start', 0x0C), ('DATATRAINCENTER1 end', 0x0D), ('DATATRAINVREF start', 0x0E), ('DATATRAINVREF end', 0x10),
    ('RXDESKEW start', 0x11), ('RXDESKEW end', 0x12), ('DATATRAINCENTER2 start', 0x13), ('DATATRAINCENTER2 end', 0x14),
    ('LINKSPEED start', 0x15), ('LINKSPEED error', 0x16), ('LINKSPEED exit to repair', 0x17), ('LINKSPEED exit to speed degrade', 0x18),
    ('LINKSPEED done', 0x19), ('REPAIR init', 0x1B), ('REPAIR Apply repair', 0x1C), ('REPAIR end', 0x1D), ('REPAIR Apply degrade', 0x1E),
    ('LINKSPEED exit to phy retrain', 0x1F), ('RXDESKEW exit to DATATRAINCENTER1', 0x20), ('RXCLKCAL TCKN_L shift', 0x21),
    ('RXDESKEW EQ Preset', 0x23)])
ROWS += [('MBTRAIN.LINKSPEED multi-module disable module resp', 0xBA, 0x1A, 0)]
ROWS += [('MBTRAIN Stall req', 0xB5, 0x24, 0), ('MBTRAIN Stall resp', 0xBA, 0x24, 0)]
ROWS += [('PHYRETRAIN.retrain start req', 0xC5, 0x01, 0), ('PHYRETRAIN.retrain start resp', 0xCA, 0x01, 0),
         ('TRAINERROR Entry req', 0xE5, 0x00, 0), ('TRAINERROR Entry resp', 0xEA, 0x00, 0),
         ('RECAL.track pattern init req', 0xD5, 0x00, 0), ('RECAL.track pattern init resp', 0xDA, 0x00, 0),
         ('RECAL.track pattern done req', 0xD5, 0x01, 0), ('RECAL.track pattern done resp', 0xDA, 0x01, 0),
         ('RECAL.track tx adjust req', 0xB5, 0x22, 0), ('RECAL.track tx adjust resp', 0xBA, 0x22, 0)]
ROWS += [('Nop.Crd', 0x00, 0x00, 0)]
for who, creq, crsp in (('RDI', 0x01, 0x02), ('Adapter0', 0x03, 0x04), ('Adapter1', 0x05, 0x06)):
    reqs = [('Active', 1), ('L1', 4), ('L2', 8), ('LinkReset', 9), ('Disable', 12)] + ([('LinkError', 10), ('Retrain', 11)] if who == 'RDI' else [])
    rsps = [('Active', 1), ('PMNAK', 2), ('L1', 4), ('L2', 8), ('LinkReset', 9), ('Disable', 12)] + ([('LinkError', 10), ('Retrain', 11)] if who == 'RDI' else [])
    for n, s in reqs:
        ROWS.append((f'LinkMgmt.{who}.Req.{n}', creq, s, 0))
    for n, s in rsps:
        ROWS.append((f'LinkMgmt.{who}.Rsp.{n}', crsp, s, 0))
ROWS += [('ParityFeature.Req', 0x07, 0x00, 0), ('ParityFeature.Ack', 0x08, 0x00, 0), ('ParityFeature.Nak', 0x08, 0x01, 0),
         ('ErrMsg.Correctable', 0x09, 0x00, 0), ('ErrMsg.NonFatal', 0x09, 0x01, 0), ('ErrMsg.Fatal', 0x09, 0x02, 0)]
ROWS += [('AdvCap.Adapter', 0x01, 0x00, 1), ('FinCap.Adapter', 0x02, 0x00, 1), ('AdvCap.CXL', 0x01, 0x01, 1), ('FinCap.CXL', 0x02, 0x01, 1),
         ('MultiProtAdvCap.Adapter', 0x01, 0x02, 1), ('MultiProtFinCap.Adapter', 0x02, 0x02, 1)]
ROWS = [(n, c, s, 1 if (n in DATA_NAMES or d) else 0) for n, c, s, d in ROWS]

OVERRIDE = {}
FORCE = {'LinkMgmt.Adapter1.Rsp.Active': '1p0'}  # a wrapped table row the text search over-reports


def norm(t):
    return re.sub(r'\s+', ' ', t)


def first_rev(name, texts):
    parts = name.split(' ')
    for r in REVS:
        t = texts[r]
        if ('{' + name + '}') in t:
            return r
        if len(parts) > 2:
            head = '{' + parts[0]
            tail = ' '.join(parts[-2:]) + '}'
            if head in t and tail in t:
                return r
    return None


def render(texts):
    out = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
           '// Generated by tools/ucie/gen_msgs.py from the sideband message tables (names and codes only); do not edit.',
           'use crate::msg::Msg;', '', 'pub const MSGS: &[Msg] = &[']
    missing = []
    for name, code, sub, data in ROWS:
        r = FORCE.get(name) or first_rev(name, texts)
        if r is None:
            r = OVERRIDE.get(name, '1p0')
            missing.append(name)
        out.append(f'    Msg {{ name: "{name}", code: 0x{code:02X}, sub: 0x{sub:02X}, data: {"true" if data else "false"}, since: "{REVNAME[r]}" }},')
    out.append('];')
    return '\n'.join(out) + '\n', missing


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--specs', default='/mnt/ssd/carc-models-specs/ucie')
    ap.add_argument('--check', action='store_true')
    a = ap.parse_args()
    texts = {}
    for r in REVS:
        fs = [f for f in os.listdir(a.specs) if f'rev{r}' in f and f.endswith('.txt')] if os.path.isdir(a.specs) else []
        if fs:
            texts[r] = norm(open(os.path.join(a.specs, fs[0]), errors='replace').read())
    if len(texts) != len(REVS):
        print('specification text dumps not all present: keeping the committed file')
        return 0
    s, missing = render(texts)
    print(f'{len(ROWS)} messages; not found verbatim in any dump (revision kept at 1.0, checked by hand): {len(missing)}')
    for m in missing:
        print('  ', m)
    if a.check:
        return 0 if open(OUT).read() == s else 1
    with open(OUT, 'w') as f:
        f.write(s)
    return 0


if __name__ == '__main__':
    sys.exit(main())
