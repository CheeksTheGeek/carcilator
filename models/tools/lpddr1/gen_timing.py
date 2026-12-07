#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates docs/ref/lpddr1/timing.toml, speed_bins.toml and burst.md (JESD209B Table 14 etc., transcribed inline).

Usage: python3 -I tools/lpddr1/gen_timing.py <out dir>            (default docs/ref/lpddr1)

The values are transcribed from JESD209B (licensed; never committed in full). Every row carries its citation. Rounding of the
ns parameters to clocks is NOT printed in the specification except for tDAL (Table 14 note 26); the nCK columns written here
are `defined here`: nck = ceil(ps / tCK_ps) in integer arithmetic. The device checker itself works in picoseconds on the real
clock edges and only uses nCK where the specification states a clock count (tMRD, tWTR, tCKE, tSRR, tSRC, tXSR clock pulses).
Page numbers are the printed footer numbers of JESD209B (PDF page = printed + 8).
"""
import os
import sys

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), '..', '..', 'docs', 'ref', 'lpddr1')
HDR = '# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209B for internal use; the specification itself is not reproduced.'

GR = ['LPDDR200', 'LPDDR266', 'LPDDR333', 'LPDDR370', 'LPDDR400']
# nominal clock period of the grade (ps): the CL = 3 tCK minimum of Table 14 (the term definitions of section 2.3: 100/133/166/185/200 MHz)
TCK_NOM = {'LPDDR200': 10000, 'LPDDR266': 7500, 'LPDDR333': 6000, 'LPDDR370': 5400, 'LPDDR400': 5000}
P53, P54, P55, P56 = 53, 54, 55, 56


def src(grade, p_a, p_b=None):
    """Printed page of the row: LPDDR200/266 tables sit on p.53-54, LPDDR333/370/400 on p.54-56."""
    return f'JESD209B §7 Table 14 (p.{p_a if grade in GR[:2] else (p_b or p_a)})'


rows = []


def P(name, grade, unit, mn=None, mx=None, variant=None, notes=(), desc=None, pg=(53, 55), **extra):
    r = {'name': name, 'grade': grade}
    if variant:
        r['variant'] = variant
    if desc:
        r['desc'] = desc
    if mn is not None:
        r['min'] = mn
    if mx is not None:
        r['max'] = mx
    r['unit'] = unit
    r['notes'] = list(notes)
    r['src'] = src(grade, *pg)
    for k, v in extra.items():
        r[k] = v
    rows.append(r)


def per(vals):
    return dict(zip(GR, vals))


# --- Table 14, one column per grade (200, 266, 333, 370, 400) -------------------------------------------------------------
tAC_max = per([7.0, 6.5, 5.5, 5.0, 5.0])
tDS_f = per([1.1, 0.8, 0.6, 0.54, 0.48])
tDS_s = per([1.2, 0.9, 0.7, 0.64, 0.58])
tDIPW = per([2.4, 1.8, 2.1, 1.9, 1.8])
tIS_f = per([1.5, 1.3, 1.1, 1.0, 0.9])
tIS_s = per([1.7, 1.5, 1.3, 1.2, 1.1])
tIPW = per([3.4, 3.0, 2.7, 2.5, 2.3])
tDQSQ = per([0.7, 0.6, 0.5, 0.45, 0.4])
tQHS = per([1.0, 0.75, 0.65, 0.5, 0.5])
tRAS = per([50, 45, 42, 42, 40])
tRRD = per([15, 15, 12, 10.8, 10])
tWTR = per([1, 1, 2, 2, 2])
tCK3 = per([10.0, 7.5, 6.0, 5.4, 5.0])
tCK2 = per([15.0, 12.0, 12.0, 12.0, 12.0])
tCK4 = per([None, None, None, 5.4, 5.0])
# tRCD / tRP: speed bin (CL-tRCD-tRP) = 3-3-3 (note 24) and 3-4-4 (note 25, all bins except LPDDR200; LPDDR200 prints one merged 30 ns cell)
tR333 = per([30.0, 22.5, 18.0, 16.2, 15.0])
tR344 = per([None, 30.0, 30.0, 21.6, 20.0])

for g in GR:
    late = g in GR[2:]
    P('tAC', g, 'ns', 2.0, tAC_max[g], desc='DQ output access time from CK/CK#', pg=(53, 54 if late else 55))
    P('tDQSCK', g, 'ns', 2.0, tAC_max[g], desc='DQS output access time from CK/CK#', pg=(53, 54))
    P('tCH', g, 'tCK', 0.45, 0.55, desc='clock high-level width', pg=(53, 54))
    P('tCL', g, 'tCK', 0.45, 0.55, desc='clock low-level width', pg=(53, 54))
    P('tHP', g, 'ns', desc='clock half period = min(tCL, tCH); derived clock quality, no limit of its own', notes=[10, 11], pg=(53, 54))
    P('tCK', g, 'ns', tCK3[g], 100.0 if late else None, variant='CL3',
      desc='clock cycle time, CL = 3' + ('' if late else ' (the printed max cell is blank for LPDDR200/266)'), notes=[12], pg=(53, 55))
    P('tCK', g, 'ns', tCK2[g], 100.0 if late else None, variant='CL2', desc='clock cycle time, CL = 2 (optional)', notes=[12], pg=(53, 55))
    if tCK4[g] is not None:
        P('tCK', g, 'ns', tCK4[g], 100.0, variant='CL4', desc='clock cycle time, CL = 4 (optional)', notes=[12], pg=(53, 55))
    for fs, d in (('fast', (tDS_f, 'input slew rate >= 1.0 V/ns', 15)), ('slow', (tDS_s, 'input slew rate >= 0.5 V/ns and < 1.0 V/ns', 16))):
        P('tDS', g, 'ns', d[0][g], variant=fs, desc='DQ and DM input setup time, ' + d[1], notes=[13, 14, d[2]], pg=(53, 55))
        P('tDH', g, 'ns', d[0][g], variant=fs, desc='DQ and DM input hold time, ' + d[1], notes=[13, 14, d[2]], pg=(53, 55))
    P('tDIPW', g, 'ns', tDIPW[g], desc='DQ and DM input pulse width', notes=[17], pg=(53, 55))
    for fs, d in (('fast', (tIS_f, 15)), ('slow', (tIS_s, 16))):
        P('tIS', g, 'ns', d[0][g], variant=fs, desc='address and control input setup time', notes=[d[1], 18], pg=(53, 55))
        P('tIH', g, 'ns', d[0][g], variant=fs, desc='address and control input hold time', notes=[d[1], 18], pg=(53, 55))
    P('tIPW', g, 'ns', tIPW[g], desc='address and control input pulse width', notes=[17], pg=(53, 55))
    P('tLZ', g, 'ns', 1.0, desc='DQ and DQS low-impedance time from CK/CK#', notes=[19], pg=(53, 55))
    P('tHZ', g, 'ns', None, tAC_max[g], desc='DQ and DQS high-impedance time from CK/CK#', notes=[19], pg=(53, 55))
    P('tDQSQ', g, 'ns', None, tDQSQ[g], desc='DQS - DQ skew', notes=[20], pg=(53, 55))
    P('tQH', g, 'ns', desc='DQ / DQS output hold time from DQS = tHP - tQHS', notes=[11], formula='tHP - tQHS', pg=(53, 55))
    P('tQHS', g, 'ns', None, tQHS[g], desc='data hold skew factor', notes=[11], pg=(53, 55))
    P('tDQSS', g, 'tCK', 0.75, 1.25, desc='write command to first DQS latching transition', pg=(53, 55))
    P('tDQSH', g, 'tCK', 0.4, desc='DQS input high-level width', pg=(53, 55))
    P('tDQSL', g, 'tCK', 0.4, desc='DQS input low-level width', pg=(53, 55))
    P('tDSS', g, 'tCK', 0.2, desc='DQS falling edge to CK setup time', pg=(53, 55))
    P('tDSH', g, 'tCK', 0.2, desc='DQS falling edge hold time from CK', pg=(53, 55))
    P('tMRD', g, 'tCK', 2, desc='MODE REGISTER SET command period', pg=(53, 55))
    P('tWPRES', g, 'ns', 0, desc='write preamble setup time', notes=[21], pg=(53, 55))
    P('tWPST', g, 'tCK', 0.4, 0.6, desc='write postamble; the maximum is not a device limit (note 22)', notes=[22], pg=(53, 55))
    P('tWPRE', g, 'tCK', 0.25, desc='write preamble', pg=(53, 55))
    P('tRPRE', g, 'tCK', 0.5, 1.1, variant='CL2', desc='read preamble, CL = 2 (optional)', notes=[23], pg=(53, 56))
    P('tRPRE', g, 'tCK', 0.9, 1.1, variant='CL3', desc='read preamble, CL = 3', notes=[23], pg=(53, 56))
    if tCK4[g] is not None:
        P('tRPRE', g, 'tCK', 0.9, 1.1, variant='CL4', desc='read preamble, CL = 4 (optional)', notes=[23], pg=(53, 56))
    P('tRPST', g, 'tCK', 0.4, 0.6, desc='read postamble', pg=(53, 56))
    P('tRAS', g, 'ns', tRAS[g], 70000.0, desc='ACTIVE to PRECHARGE command period', pg=(54, 56))
    P('tRC', g, 'ns', desc='ACTIVE to ACTIVE command period = tRAS + tRP', formula='tRAS + tRP', pg=(54, 56))
    for dens, v in (('64Mb-256Mb', 80.0), ('512Mb', 110.0), ('1Gb-2Gb', 140.0)):
        P('tRFC', g, 'ns', v, variant=dens,
          desc='AUTO REFRESH to ACTIVE / AUTO REFRESH command period' + (' (the LPDDR200/266 table omits the 64 Mb row; the LPDDR333/370/400 table groups it with 128/256 Mb: used for all)' if dens == '64Mb-256Mb' else ''),
          pg=(54, 56))
    P('tRCD', g, 'ns', tR333[g], variant='3-3-3', desc='ACTIVE to READ or WRITE delay, speed bin (CL-tRCD-tRP) = 3-3-3', notes=[24], pg=(54, 56))
    P('tRP', g, 'ns', tR333[g], variant='3-3-3', desc='PRECHARGE command period, speed bin 3-3-3', notes=[24], pg=(54, 56))
    if tR344[g] is not None:
        P('tRCD', g, 'ns', tR344[g], variant='3-4-4', desc='ACTIVE to READ or WRITE delay, speed bin 3-4-4', notes=[25], pg=(54, 56))
        P('tRP', g, 'ns', tR344[g], variant='3-4-4', desc='PRECHARGE command period, speed bin 3-4-4', notes=[25], pg=(54, 56))
    P('tRRD', g, 'ns', tRRD[g], desc='ACTIVE bank A to ACTIVE bank B delay', pg=(54, 56))
    P('tWR', g, 'ns', 15.0, desc='write recovery time', pg=(54, 56))
    P('tDAL', g, 'tCK', desc='auto precharge write recovery + precharge time = ceil(tWR/tCK) + ceil(tRP/tCK) (each term rounded up)', notes=[26],
      formula='ceil(tWR/tCK) + ceil(tRP/tCK)', pg=(54, 56))
    P('tWTR', g, 'tCK', tWTR[g], desc='internal write to read command delay', pg=(54, 56))
    P('tXSR', g, 'ns', 200.0, desc='self refresh exit to next valid command delay (the text of 5.11 calls it tXS)', notes=[27], pg=(54, 56))
    P('tXP', g, 'ns', 25.0, desc='exit power down to next valid command delay', notes=[28], pg=(54, 56))
    P('tCKE', g, 'tCK', 2, desc='CKE minimum pulse width (high and low pulse width)', pg=(54, 56))
    P('tREF', g, 'ms', None, 64.0, desc='refresh period', pg=(54, 56))
    P('tSRR', g, 'tCK', 2, desc='MRS for SRR to READ (§3.2.3 text and Figure 9 note 5 call it tSSR)', pg=(54, 56))
    P('tSRC', g, 'tCK', desc='READ of SRR to next valid command = CL + 1', formula='CL + 1', pg=(54, 56))
    P('tTQ', g, 'ms', 2, desc='internal temperature sensor to valid temperature output enable', pg=(54, 56))
    P('tINIT', g, 'us', 200, desc='valid clocks with NOP/DESELECT before the first command (initialization step 3; deep power-down exit, §5.13)',
      src='JESD209B §3.1 step 3 (p.10); §5.13 (p.45)')

# tREFI per density and width (Table 2, p.3) -- note 30 (Table 14): at most 8 refresh commands posted, max interval 8 x tREFI
refi = []
x16 = {'64Mb': 15.6, '128Mb': 15.6, '256Mb': 7.8, '512Mb': 7.8, '1Gb': 7.8, '2Gb': 7.8}
x32 = {'64Mb': 15.6, '128Mb': 15.6, '256Mb': 15.6, '512Mb': 7.8, '1Gb': 7.8, '2Gb': 7.8}
for w, t in ((16, x16), (32, x32)):
    for d, v in t.items():
        refi.append((d, w, v))


def fmt(x):
    if isinstance(x, bool):
        return 'true' if x else 'false'
    if isinstance(x, int):
        return str(x)
    if isinstance(x, float):
        return repr(x)
    if isinstance(x, str):
        return '"' + x.replace('"', '\\"') + '"'
    if isinstance(x, list):
        return '[' + ', '.join(fmt(i) for i in x) + ']'
    raise TypeError(x)


def ceil_div(a, b):
    return -(-a // b)


def ps(ns):
    return int(round(ns * 1000))


unresolved = [
    'LPDDR333 tRCD/tRP speed bin 3-4-4 prints 30 ns although 4 x 6.0 ns = 24 ns (LPDDR370: 21.6 = 4 x 5.4 and LPDDR400: 20 = 4 x 5.0 are exact). Recorded as printed (Table 14 p.56 note 25); the model takes 30 ns for the LPDDR333 3-4-4 bin.',
    'LPDDR200 prints one merged 30 ns cell for tRCD and for tRP across the 3-3-3 and 3-4-4 rows; note 25 excludes LPDDR200 from the 3-4-4 bin. Recorded as a single 3-3-3 value of 30 ns (3 x 10 ns); the 3-4-4 bin does not exist for LPDDR200.',
    'tCK max (100 ns) is printed only in the LPDDR333/370/400 table; the LPDDR200/266 cells are blank. The model uses 100 ns for all grades, defined here (no grade prints a larger value).',
    'CL = 4 is printed only for LPDDR370 and LPDDR400 (5.4 / 5.0 ns); LPDDR333 prints "-" and the LPDDR200/266 tables have no CL = 4 row.',
    'The LPDDR200/266 tRFC rows list 128/256 Mb, 512 Mb and 1/2 Gb; the LPDDR333/370/400 rows list 64/128/256 Mb. The 64 Mb density takes the 80 ns row.',
    'tWTR is 1 tCK for LPDDR200/266 and 2 tCK for LPDDR333/370/400.',
    'tWPST: the maximum (0.6 tCK) is not a device limit (note 22); only the minimum is checked.',
    'The text of 5.11 and Table 7 note 7 call the self refresh exit time tXS while Table 14 prints tXSR; tSRR is printed tSSR in §3.2.3 text and Figure 9 note 5 (Table 14 prints tSRR).',
    'Table 14 prints no rounding rule except note 26 (tDAL). Every other ns -> nCK column of this file is defined here: ceil(ps / tCK_ps). The device checks ns rules in picoseconds on the real clock edges.',
    'tREFI is 15.6 or 7.8 us as printed in Table 2 (64 ms / 4096 = 15.625 us, 64 ms / 8192 = 7.8125 us: the printed, rounded values are used).',
    'Table 14 prints no tHP/tQH value of its own: tHP = min(tCL, tCH) is a clock-quality definition and tQH = tHP - tQHS (note 11); both are device-output guarantees, not checked limits.',
    'JESD209B §3 prints "2 Gb has 1,147,483,648 bits" (p.10); §2.2 (p.2) and the addressing table give 2,147,483,648.',
]

out = [HDR, 'unresolved = [']
out += ['  ' + fmt(u) + ',' for u in unresolved]
out += [']', '', '[meta]',
        'source = "JEDEC JESD209B (February 2010), section 7 Table 14 (AC timings), Table 2 (addressing / tREFI), section 3.1 (initialization)"',
        'grades = ' + fmt(GR),
        'row_schema = "one [[param]] per (name, grade, variant); keys: name, grade, variant (CL2|CL3|CL4|fast|slow|3-3-3|3-4-4|density group), desc, min, max, unit, notes, src, formula"',
        'absent_min_max = "a missing min or max key means the cell printed a dash or was blank (no limit)"',
        'unit_semantics = "ns, us and ms are absolute times; tCK is a fraction of the clock period (tCH, tDQSS, ...) or a clock count (tMRD, tWTR, tCKE, tSRR)"',
        'rounding = "defined here: ps = round(ns x 1000); nck = ceil(ps / tCK_ps) (integer arithmetic); tDAL: ceil(tWR/tCK) + ceil(tRP/tCK) (Table 14 note 26). [[resolved]] rows give the nominal-clock values"',
        'nominal_tck_ps = ' + '{ ' + ', '.join(f'{g} = {TCK_NOM[g]}' for g in GR) + ' }',
        '']
for r in rows:
    out.append('[[param]]')
    for k in ('name', 'grade', 'variant', 'desc', 'min', 'max', 'unit', 'notes', 'formula', 'src'):
        if k in r:
            out.append(f'{k} = {fmt(r[k])}')
    out.append('')
for d, w, v in refi:
    out += ['[[refi]]', f'density = "{d}"', f'width = {w}', f'tREFI_us = {v}',
            'src = "JESD209B §2.2 Table 2 (p.3); Table 14 note 30 (max 8 x tREFI between refresh commands)"', '']

# resolved nCK at each grade's nominal clock (CL = 3 bin): defined here
out.append('# ---- nCK at the nominal clock of the grade (defined here: ceil(ps / tCK))')
ns_names = ['tRAS', 'tRRD', 'tWR', 'tXSR', 'tXP']
for g in GR:
    tck = TCK_NOM[g]
    for n in ns_names:
        r = [x for x in rows if x['grade'] == g and x['name'] == n][0]
        p = ps(r['min'])
        out += ['[[resolved]]', f'grade = "{g}"', f'name = "{n}"', f'tck_ps = {tck}', f'min_ps = {p}', f'min_nck = {ceil_div(p, tck)}',
                'src = "defined here (ceil)"', '']
    for b, tab in (('3-3-3', tR333), ('3-4-4', tR344)):
        if tab[g] is None:
            continue
        p = ps(tab[g])
        for n in ('tRCD', 'tRP'):
            out += ['[[resolved]]', f'grade = "{g}"', f'name = "{n}"', f'variant = "{b}"', f'tck_ps = {tck}', f'min_ps = {p}', f'min_nck = {ceil_div(p, tck)}',
                    'src = "defined here (ceil)"', '']
        rc = ps(tRAS[g]) + p
        out += ['[[resolved]]', f'grade = "{g}"', 'name = "tRC"', f'variant = "{b}"', f'tck_ps = {tck}', f'min_ps = {rc}', f'min_nck = {ceil_div(rc, tck)}',
                'src = "defined here (tRC = tRAS + tRP, ceil)"', '']
        dal = ceil_div(ps(15.0), tck) + ceil_div(p, tck)
        out += ['[[resolved]]', f'grade = "{g}"', 'name = "tDAL"', f'variant = "{b}"', f'tck_ps = {tck}', f'min_nck = {dal}',
                'src = "JESD209B §7 Table 14 note 26 (each term rounded up)"', '']
    for dens, v in (('64Mb-256Mb', 80.0), ('512Mb', 110.0), ('1Gb-2Gb', 140.0)):
        p = ps(v)
        out += ['[[resolved]]', f'grade = "{g}"', 'name = "tRFC"', f'variant = "{dens}"', f'tck_ps = {tck}', f'min_ps = {p}', f'min_nck = {ceil_div(p, tck)}',
                'src = "defined here (ceil)"', '']
open(os.path.join(OUT, 'timing.toml'), 'w').write('\n'.join(out) + '\n')

# ---- speed_bins.toml ----------------------------------------------------------------------------------------------------
sb = [HDR,
      '# Speed grades of JESD209B (section 2.3 definitions; Table 14). A grade has a clock window per CAS latency and one or two',
      '# (CL - tRCD - tRP) bins. CL = 2 and CL = 4 are optional (section 2.1, 3.2.1.3).', '']
for g in GR:
    tck = TCK_NOM[g]
    sb += ['[[grade]]', f'name = "{g}"', f'nominal_mhz = {round(1e6 / tck)}', f'nominal_tck_ps = {tck}', f'transfers_mts = {2 * round(1e6 / tck)}',
           'src = "JESD209B §2.3 (p.9)"', '']
    for cl, tab in ((2, tCK2), (3, tCK3), (4, tCK4)):
        if tab[g] is None:
            continue
        pre = (0.5, 1.1) if cl == 2 else (0.9, 1.1)
        sb += ['[[cl]]', f'grade = "{g}"', f'cl = {cl}', f'optional = {fmt(cl != 3)}', f'tck_min_ps = {ps(tab[g])}', 'tck_max_ps = 100000',
               f'tRPRE_min_milli = {int(pre[0] * 1000)}', f'tRPRE_max_milli = {int(pre[1] * 1000)}',
               'src = "JESD209B §7 Table 14 (tCK, tRPRE rows)"', '']
    for b, tab in (('3-3-3', tR333), ('3-4-4', tR344)):
        if tab[g] is None:
            continue
        sb += ['[[bin]]', f'grade = "{g}"', f'name = "{b}"', f'tRCD_ps = {ps(tab[g])}', f'tRP_ps = {ps(tab[g])}',
               'src = "JESD209B §7 Table 14 notes 24, 25"', '']
open(os.path.join(OUT, 'speed_bins.toml'), 'w').write('\n'.join(sb) + '\n')

# ---- burst.md: generated from the rule of Table 4 ---------------------------------------------------------------------------
def burst(bl, start, interleave):
    """JESD209B Table 4: sequential = (start + i) mod bl; interleaved = (start XOR i) (both wrap inside the block of bl)."""
    return [((start + i) % bl) if not interleave else (start ^ i) for i in range(bl)]


md = ['<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209B for internal use; the specification itself is not reproduced. -->', '',
      '# LPDDR burst order (generated by tools/lpddr1/gen_timing.py)', '',
      'JESD209B §3.2.1.1 Table 4 (p.14-15), generated from the rule: sequential order is (start + i) mod BL, interleaved order is (start XOR i), both inside the',
      'BL-aligned block selected by the high column bits (notes 2-6). Burst lengths 2, 4, 8 and the optional 16. The unit test `kat_tables` checks',
      'a few hand-typed rows of Table 4 against the rule, so a generator bug cannot hide here.', '']
for bl in (2, 4, 8, 16):
    md += [f'## BL = {bl}', '', '| start | sequential | interleaved |', '|---|---|---|']
    for s in range(bl):
        md.append(f'| {s:X} | ' + '-'.join(f'{x:X}' for x in burst(bl, s, False)) + ' | ' + '-'.join(f'{x:X}' for x in burst(bl, s, True)) + ' |')
    md.append('')
open(os.path.join(OUT, 'burst.md'), 'w').write('\n'.join(md))
print(f'timing.toml: {len(rows)} param rows, {len(refi)} refi rows; speed_bins.toml; burst.md')
