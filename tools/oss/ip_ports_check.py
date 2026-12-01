#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Port-compatibility probe of a public design's instance of a generated Xilinx IP against our shell generated for the design's configuration.

Usage: ip_ports_check.py <gen_shell.py> <design file> <module name> <config.json> [more configs...]

Finds the instance `<module name> <label> ( .port(...), ... )` in the design file, generates our shell for each configuration under that
module name (tools/qdma/gen_shell.py or tools/xdma/gen_shell.py: the argument), and reports the ports the design connects that the
shell does not have (a connection to a port that is not there is a compile error in any simulator) and the shell's inputs the design
leaves unconnected (they float, which the shell may treat as a protocol error). Exit 0 when every configuration has no missing port.
"""
import json
import os
import re
import subprocess
import sys
import tempfile


def main():
    gen, design, module, cfgs = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
    txt = open(design).read()
    txt = re.sub(r'//.*', '', txt)
    m = re.search(r'\b' + re.escape(module) + r'\s+(?:#\s*\([^;]*?\)\s*)?\w+\s*\((.*?)\)\s*;', txt, re.S)
    if not m:
        raise SystemExit(f'ip_ports_check: no instance of {module} in {design}')
    inst = re.findall(r'\.(\w+)\s*\(', m.group(1))
    print(f'{os.path.basename(design)}: instance of {module} connects {len(inst)} ports')
    worst = 0
    for c in cfgs:
        cfg = json.load(open(c))
        cfg['Component_Name'] = module
        d = tempfile.mkdtemp(dir=os.environ.get('TMPDIR'))
        cj, sv = os.path.join(d, 'c.json'), os.path.join(d, 's.sv')
        json.dump(cfg, open(cj, 'w'))
        r = subprocess.run([sys.executable, '-I', gen, cj, sv], capture_output=True, text=True)
        if r.returncode:
            print(f'{os.path.basename(c)}: shell generation failed: {r.stderr.strip()}')
            worst = 1
            continue
        mm = re.search(r'^module ' + re.escape(module) + r' \((.*?)\);', open(sv).read(), re.S | re.M)
        ports = {}
        for line in mm.group(1).split('\n'):
            x = re.match(r'\s*(input|output) wire (?:\[\d+:0\] )?(\w+),?\s*$', line)
            if x:
                ports[x.group(2)] = x.group(1)
        missing = [p for p in inst if p not in ports]
        unconn = [p for p, dr in ports.items() if dr == 'input' and p not in inst]
        print(f'{os.path.basename(c)}: shell has {len(ports)} ports; connected by the design but missing in the shell: {len(missing)}'
              + (f' {missing}' if missing else '') + f'; shell inputs the design leaves unconnected: {len(unconn)}' + (f' {unconn}' if unconn else ''))
        worst |= bool(missing)
    sys.exit(worst)


main()
