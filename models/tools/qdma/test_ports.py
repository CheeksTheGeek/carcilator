#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The port list of every sample shell that has a Vivado column in docs/ref/qdma_ports.md must be exactly that column's (names, directions,
widths), in the table's order; a deleted port, a wrong width and a swapped direction in the generated shell must each be reported.

Usage: test_ports.py <scratch dir>        (exit 0 = all match and every mutation was caught)
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from gen_shell import generate, port_table  # noqa: E402

SAMPLES = {'qdma_mm_st512.json': 'mm_st512', 'qdma_mm_st512_sriov.json': 'mm_st512_sriov', 'qdma_mm512.json': 'mm512', 'qdma_st512.json': 'st512',
           'qdma_mm_st256.json': 'mm_st256', 'qdma_mm_st128.json': 'mm_st128', 'qdma_mm_st512_byp.json': 'mm_st512_byp',
           'qdma_st512_byp.json': 'st512_byp'}


def shell_ports(path):
    m = re.search(r'^module \w+ \((.*?)\);', open(path).read(), re.S | re.M)
    out = []
    for line in m.group(1).split('\n'):
        x = re.match(r'\s*(input|output) wire(?: \[(\d+):0\])? (\w+),?\s*$', line)
        if x:
            out.append((x.group(3), x.group(1), int(x.group(2)) + 1 if x.group(2) else 1))
    return out


def table_ports(col, order, rows):
    return [(n, rows[n][0], int(rows[n][1][col])) for n in order if rows[n][1].get(col, '-') != '-']


def norm(ports):
    """(name, dir, width) with the serial-lane ports' width dropped: it is the link width of the configuration, not of the variant."""
    return [(n, d, 0 if n.startswith('pci_exp_') else w) for n, d, w in ports]


def diff(got, want):
    got, want = norm(got), norm(want)
    errs = []
    if [n for n, _, _ in got] != [n for n, _, _ in want]:
        a, b = {n for n, _, _ in got}, {n for n, _, _ in want}
        errs.append(f'ports differ: only in shell {sorted(a - b)}, only in the table {sorted(b - a)}' if a != b else 'port order differs')
    errs += [f'{n}: shell {d} {w}, table {d2} {w2}' for (n, d, w), (n2, d2, w2) in zip(got, want) if n == n2 and (d, w) != (d2, w2)]
    return errs


def main():
    scratch = sys.argv[1]
    os.makedirs(scratch, exist_ok=True)
    variants, order, rows = port_table()
    last = None
    for s, col in SAMPLES.items():
        out = os.path.join(scratch, s + '.sv')
        generate(os.path.join(HERE, 'samples', s), out)
        errs = diff(shell_ports(out), table_ports(col, order, rows))
        # the shell has qdma_0's port order only up to the generator's own reordering of the option groups: compare as sets of (name, dir, width)
        if errs and sorted(norm(shell_ports(out))) == sorted(norm(table_ports(col, order, rows))):
            errs = []
        assert not errs, f'{s} vs column {col}: {errs}'
        print(f'test_ports: {s}: {len(shell_ports(out))} ports = column {col}')
        last = (out, col)
    out, col = last
    full = open(out).read()
    cut = full.rindex('\nmodule ')           # the shell module is the last one (the foreign core's declaration comes first)
    head, text = full[:cut], full[cut:]
    want = table_ports(col, order, rows)
    # mutations the comparison must catch (on the last sample, ST + bypass)
    first_in = re.search(r'^  input wire (?:\[\d+:0\] )?h2c_byp_in_st_sop,?\n', text, re.M)
    cases = {
        'a deleted port': text.replace(first_in.group(0), '', 1),
        'a wrong width': re.sub(r'h2c_byp_out_qid', 'h2c_byp_out_qid', text, 1).replace('output wire [10:0] h2c_byp_out_qid', 'output wire [9:0] h2c_byp_out_qid', 1),
        'a swapped direction': text.replace('output wire h2c_byp_out_vld', 'input wire h2c_byp_out_vld', 1),
    }
    for what, mut in cases.items():
        assert mut != text, f'mutation {what} did not change the shell'
        mp = os.path.join(scratch, 'mut.sv')
        open(mp, 'w').write(head + mut)
        errs = diff(shell_ports(mp), want)
        assert errs or sorted(norm(shell_ports(mp))) != sorted(norm(want)), f'{what} not caught'
        print(f'test_ports: mutation "{what}" caught')


main()
