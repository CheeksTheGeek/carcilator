#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Check that a shell configuration json is the configuration of a public design's IP tcl.

Usage: tcl_cfg_check.py [--lenient] <ip tcl> <config.json>

Every `CONFIG.<name> <value>` of the tcl (the property list of `set_property -dict [list ...]`, commented lines ignored) must be a key of the json
with the same value (case-insensitive key, `{}` and quotes stripped). Keys of the json that the tcl does not set are the IP's defaults (or
derived values such as the AXI data width of a link configuration) and are only listed. Exit 1 on a missing key or a different value.
--lenient: a key of the tcl that the json lacks (board interface names, the other physical functions' properties, ...: nothing the shell models) is
only listed, a key in both with a different value still fails.
"""
import json
import re
import sys


def main():
    args = [a for a in sys.argv[1:] if a != '--lenient']
    lenient = '--lenient' in sys.argv[1:]
    tcl = open(args[0]).read()
    cfg = {k.lower(): str(v) for k, v in json.load(open(args[1])).items()}
    props = {}
    for line in tcl.split('\n'):
        line = line.split('#', 1)[0]
        for k, v in re.findall(r'CONFIG\.(\w+)\s+([^\s\\]+)', line):
            props[k.lower()] = v.strip('{}"')
    if not props:
        raise SystemExit(f'tcl_cfg_check: no CONFIG.* properties in {args[0]}')
    bad = 0
    unmodelled = []
    for k, v in props.items():
        if v.startswith('$'):
            unmodelled.append(f'{k} (= {v}, a build variable of the design: its value is set by script/build.tcl)')
            continue
        if k not in cfg:
            if lenient:
                unmodelled.append(k)
                continue
            print(f'tcl_cfg_check: {k} = {v} is set by the design but missing from {args[1]}')
            bad += 1
        elif cfg[k].lower() != v.lower():
            print(f'tcl_cfg_check: {k}: design {v}, json {cfg[k]}')
            bad += 1
    extra = sorted(set(cfg) - set(props) - {'component_name'})
    print(f'tcl_cfg_check: {len(props) - len(unmodelled)} of {len(props)} properties of {args[0].split("/")[-1]} match; json-only (IP defaults / derived): {", ".join(extra)}')
    if unmodelled:
        print(f'tcl_cfg_check: not modelled by the shell (ignored): {", ".join(unmodelled)}')
    sys.exit(1 if bad else 0)


main()
