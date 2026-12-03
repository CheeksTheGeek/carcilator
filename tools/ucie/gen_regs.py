#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Extract the D2D/PHY Register Block (UCIe 4.0 section 9.5.3: the UCIe Register Block Header, the D2D Adapter registers, the PHY registers) from the text dump of the specification
and generate crates/ucie/src/regs_table.rs (field table: register, byte offset, bit range, attribute, default) and rtl/ucie_ref/ucie_regs.svh (reset / write-mask / write-1-to-clear
dword functions for the SystemVerilog reference module).

Usage: gen_regs.py [--spec FILE] [--check]
Each field row of a register table is "<bit or hi:lo> <attribute> <description>"; the default is the first "Default ... is <value>" of the description (hexadecimal with an h suffix,
binary with b, plain decimal otherwise); a field without a parseable default has default 0 and is listed on stderr. Attributes: RW (read / write), RW1C / RW1CS (write 1 clears),
RO / ROS (read only), RsvdP / RsvdZ (reserved, read 0). Other attributes are listed on stderr and are treated as read only.
"""
import argparse
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, '..', '..'))
SPEC = '/mnt/ssd/carc-models-specs/ucie/UCIe_Specification_rev4p0_ver1p0_final_2026Nov12_public_clean.txt'
OUT_RS = os.path.join(ROOT, 'crates/ucie/src/regs_table.rs')
OUT_SV = os.path.join(ROOT, 'rtl/ucie_ref/ucie_regs.svh')

HEAD = re.compile(r'^9\.5\.\d\.(\d+)\s+(.+?)\s*\(\s*[O0]ffset\s+([0-9A-Fa-f]+)h?\s*\)')
ROW = re.compile(r'^\s+(\d+)(?::(\d+))?\s+(RO|ROS|RW|RW1C|RW1CS|RWS|RWL|RW1S|RsvdP|RsvdZ|HwInit|RWO|RW1)\b(.*)$')
DEF = re.compile(r'Default(?:\s+Value)?(?:\s+is|\s+value\s+is|:)?\s*(?:set to\s*)?([0-9A-Fa-f]+)\s*(h|b)?\b')
ATTRS_OK = {'RO': 'RO', 'ROS': 'RO', 'RW': 'RW', 'RW1C': 'W1C', 'RW1CS': 'W1C', 'RWS': 'RW', 'RWL': 'RW', 'RW1S': 'RW', 'RsvdP': 'RSVD', 'RsvdZ': 'RSVD', 'HwInit': 'RO', 'RWO': 'RW', 'RW1': 'RW'}


BLOCKS = (('dvsec', r'^9\.5\.1\.\d+\s', r'^9\.5\.2\s', 44200), ('d2dphy', r'^9\.5\.3\.\d+\s', r'^9\.5\.4\s', 5000))
ANYHEAD = re.compile(r'^9\.5\.\d+\.\d+\s')


def parse(spec):
    """The registers of the UCIe Link DVSEC (block 0: configuration space of the Link DVSEC, byte offsets from the start of the DVSEC) and of the D2D/PHY Register Block (block 1)."""
    lines = open(spec, encoding='utf-8', errors='replace').read().split('\n')
    regs = []
    for blk, (name, head, endrx, after) in enumerate(BLOCKS):
        start = next(i for i, l in enumerate(lines) if i > after and re.match(r'^9\.5\.(1|3)\s', l) and ('UCIe Link DVSEC' in l or 'D2D/PHY Register Block' in l))
        end = next(i for i, l in enumerate(lines) if i > start and re.match(endrx, l))
        cur = None
        for l in lines[start:end]:
            if ANYHEAD.match(l):
                m = HEAD.match(l)
                cur = None
                if m and (re.match(head, l)):
                    cur = {'blk': blk, 'num': int(m.group(1)), 'name': re.sub(r'\s+', ' ', m.group(2)), 'off': int(m.group(3), 16), 'fields': []}
                    regs.append(cur)
                continue
            if cur is None:
                continue
            r = ROW.match(l)
            if r:
                hi = int(r.group(1))
                lo = int(r.group(2)) if r.group(2) else hi
                if r.group(2):
                    hi, lo = int(r.group(1)), int(r.group(2))
                cur['fields'].append({'hi': hi, 'lo': lo, 'attr': r.group(3), 'desc': r.group(4)})
            elif cur['fields'] and l.strip() and not l.startswith('UCIe Specification') and not l.startswith('November') and not l.strip().startswith('Table '):
                cur['fields'][-1]['desc'] += ' ' + l.strip()
    return regs


def default_of(f):
    i = f['desc'].find('Default')
    if i < 0:
        return None
    t = re.sub(r'^Default(\s+Value)?(\s+is|\s+value\s+is|:)?\s*(set to\s*)?', '', f['desc'][i:])
    for rx, base in ((r'^([0-9A-Fa-f]+)h\b', 16), (r'^([01]+)b\b', 2), (r'^(\d+)\b', 10)):
        m = re.match(rx, t)
        if m:
            return int(m.group(1), base)
    return None


def build(regs):
    out = []
    warn = []
    for r in regs:
        for f in r['fields']:
            a = ATTRS_OK.get(f['attr'])
            if a is None:
                warn.append(f"[{r['blk']}] {r['name']} bits {f['hi']}:{f['lo']}: attribute {f['attr']} treated as RO")
                a = 'RO'
            d = default_of(f)
            if d is None and a != 'RSVD':
                warn.append(f"[{r['blk']}] {r['name']} bits {f['hi']}:{f['lo']}: no default found, 0")
            out.append((r['blk'], r['name'], r['off'], f['lo'], f['hi'], a, d or 0))
    # the two header registers whose tables are laid out differently in the text (Table 9-5: field / bit location / value; Table 9-26 gives bits and attributes but its heading has no offset)
    out += [(0, 'PCI Express Extended Capability Header', 0x0, 0, 15, 'RO', 0x23), (0, 'PCI Express Extended Capability Header', 0x0, 16, 19, 'RO', 0x1),
            (0, 'PCI Express Extended Capability Header', 0x0, 20, 31, 'RO', 0x0),
            (1, 'UCIe Register Block Header', 0x0, 0, 15, 'RO', 0xd2de), (1, 'UCIe Register Block Header', 0x0, 16, 31, 'RO', 0x0), (1, 'UCIe Register Block Header', 0x0, 32, 35, 'RO', 0x1),
            (1, 'UCIe Register Block Header', 0x0, 36, 63, 'RSVD', 0x0), (1, 'UCIe Register Block Header', 0x0, 64, 95, 'RO', 0x2000), (1, 'UCIe Register Block Header', 0x0, 96, 127, 'RSVD', 0x0)]
    return out, warn


def render_rs(rows):
    s = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '// Generated by tools/ucie/gen_regs.py from UCIe 4.0 sections 9.5.1 (UCIe Link DVSEC) and 9.5.3 (D2D/PHY Register Block). Do not edit.',
         '',
         '/// One field of a register: block (0 UCIe Link DVSEC, 1 D2D/PHY Register Block), register name, byte offset of the register, bit range within the register (up to 128 bits),',
         '/// attribute, default (the value the text gives; 0 where it gives none).',
         '#[derive(Clone, Copy, Debug, PartialEq, Eq)]',
         'pub struct Field {',
         '    pub blk: u8,',
         "    pub reg: &'static str,",
         '    pub off: u32,',
         '    pub lo: u32,',
         '    pub hi: u32,',
         '    pub attr: Attr,',
         '    pub default: u64,',
         '}',
         '',
         '/// Field attributes: read / write, write 1 to clear, read only, reserved (reads 0, writes ignored).',
         '#[derive(Clone, Copy, Debug, PartialEq, Eq)]',
         'pub enum Attr {',
         '    Rw,',
         '    W1c,',
         '    Ro,',
         '    Rsvd,',
         '}',
         '',
         'pub const FIELDS: &[Field] = &[']
    amap = {'RW': 'Rw', 'W1C': 'W1c', 'RO': 'Ro', 'RSVD': 'Rsvd'}
    for (blk, n, off, lo, hi, a, d) in rows:
        s.append(f'    Field {{ blk: {blk}, reg: "{n}", off: 0x{off:x}, lo: {lo}, hi: {hi}, attr: Attr::{amap[a]}, default: 0x{d:x} }},')
    s.append('];')
    s.append('')
    return '\n'.join(s)


def dword_masks(rows):
    """(block, dword byte offset) -> [reset, rw mask, w1c mask, defined mask] of the 32-bit dwords the fields cover (absolute bit position = register offset * 8 + bit)."""
    dw = {}
    for (blk, n, off, lo, hi, a, d) in rows:
        for b in range(lo, min(hi, 127) + 1):
            ab = off * 8 + b
            o = (ab // 32) * 4
            e = dw.setdefault((blk, o), [0, 0, 0, 0])
            bit = ab % 32
            e[3] |= 1 << bit
            if a == 'RW':
                e[1] |= 1 << bit
            if a == 'W1C':
                e[2] |= 1 << bit
            if a != 'RSVD' and b - lo < 64 and (d >> (b - lo)) & 1:
                e[0] |= 1 << bit
    return dw


def render_sv(rows):
    dw = dword_masks(rows)
    s = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
         '// Generated by tools/ucie/gen_regs.py from UCIe 4.0 sections 9.5.1 and 9.5.3. Do not edit.',
         '// For block b (0 UCIe Link DVSEC, 1 D2D/PHY Register Block) and the byte offset o of a dword: rg_def (a defined bit mask: 0 means the dword is not a register dword), rg_rst (reset',
         '// value), rg_rw (read / write bits), rg_w1c (write-1-to-clear bits); every other defined bit is read only (reads the reset value), reserved bits read 0.']
    for fn, idx in (('rg_def', 3), ('rg_rst', 0), ('rg_rw', 1), ('rg_w1c', 2)):
        s.append(f"function automatic [31:0] {fn}(input b, input [15:0] o);")
        s.append('  begin')
        s.append('    case ({b, o})')
        for (blk, o) in sorted(dw):
            s.append(f"      {{1'b{blk}, 16'h{o:04x}}}: {fn} = 32'h{dw[(blk, o)][idx]:08x};")
        s.append(f"      default: {fn} = 32'h0;")
        s.append('    endcase')
        s.append('  end')
        s.append('endfunction')
    return '\n'.join(s) + '\n'


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--spec', default=SPEC)
    ap.add_argument('--check', action='store_true')
    a = ap.parse_args()
    regs = parse(a.spec)
    rows, warn = build(regs)
    for w in warn:
        print('gen_regs: ' + w, file=sys.stderr)
    rs, sv = render_rs(rows), render_sv(rows)
    print(f'gen_regs: {len(regs)} registers, {len(rows)} fields, {len(dword_masks(rows))} dwords')
    if a.check:
        ok = open(OUT_RS).read() == rs and open(OUT_SV).read() == sv
        if not ok:
            print('gen_regs: generated files are out of date', file=sys.stderr)
            sys.exit(1)
        return
    open(OUT_RS, 'w').write(rs)
    open(OUT_SV, 'w').write(sv)


if __name__ == '__main__':
    main()
