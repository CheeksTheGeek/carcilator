#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Fault numbers of crates/axipcie3/src/fault.rs for the +A3_FAULT=<n> plusarg and the rule each one breaks.

Usage: fault_index.py <FaultName>...     prints `<n> <FaultName> <rule id>` per name (n = 1 + position in Fault::ALL, as Fault::from_index)
       fault_index.py --all              prints every fault
"""
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
fs = open(os.path.join(ROOT, 'crates', 'axipcie3', 'src', 'fault.rs')).read()
rs = open(os.path.join(ROOT, 'crates', 'axipcie3', 'src', 'rules.rs')).read()
allv = re.findall(r'Fault::(\w+)', re.search(r"pub const ALL: &'static \[Fault\] = &\[(.*?)\];", fs, re.S).group(1))
rule_of = dict(re.findall(r'^\s+(\w+) => Rule::(\w+),', fs, re.M))
ids = {m.group(1): m.group(2) for m in re.finditer(r'^\s+(\w+), "(A3-[A-Z0-9-]+)", ', rs, re.M)}
names = allv if sys.argv[1:] == ['--all'] else sys.argv[1:]
for n in names:
    print(allv.index(n) + 1, n, ids[rule_of[n]])
