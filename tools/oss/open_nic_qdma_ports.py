#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Port-compatibility probe of Xilinx/open-nic-shell's QDMA instantiation against our qdma shell (no simulation).

Usage: open_nic_qdma_ports.py <open-nic-shell clone> <qdma shell sample.json> [more samples...]

Reads the `qdma_no_sriov qdma_inst (...)` instance of src/qdma_subsystem/qdma_subsystem_qdma_wrapper.v (the only place the design touches the
QDMA IP), generates our shell under that module name for each sample configuration (tools/qdma/gen_shell.py) and reports the ports the design
connects that the shell does not have, and the shell's inputs the design leaves unconnected. Exit 0 when every connected port exists.
"""
import json
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
GEN = os.path.join(HERE, '..', 'qdma', 'gen_shell.py')


def main():
    clone, samples = sys.argv[1], sys.argv[2:]
    w = open(os.path.join(clone, 'src/qdma_subsystem/qdma_subsystem_qdma_wrapper.v')).read()
    inst = re.findall(r'\.(\w+)\s*\(', re.search(r'qdma_no_sriov qdma_inst \((.*?)\n    \);', w, re.S).group(1))
    print(f'open-nic-shell instance qdma_no_sriov: {len(inst)} connected ports')
    ok = False
    for s in samples:
        cfg = json.load(open(s))
        cfg['Component_Name'] = 'qdma_no_sriov'
        d = tempfile.mkdtemp(dir=os.environ.get('TMPDIR'))
        cj, sv = os.path.join(d, 'c.json'), os.path.join(d, 's.sv')
        json.dump(cfg, open(cj, 'w'))
        r = subprocess.run([sys.executable, '-I', GEN, cj, sv], capture_output=True, text=True)
        if r.returncode:
            print(f'{os.path.basename(s)}: shell generation failed: {r.stderr.strip()}')
            continue
        m = re.search(r'^module qdma_no_sriov \((.*?)\);', open(sv).read(), re.S | re.M)
        ports = {}
        for line in m.group(1).split('\n'):
            x = re.match(r'\s*(input|output) wire (?:\[\d+:0\] )?(\w+),?\s*$', line)
            if x:
                ports[x.group(2)] = x.group(1)
        missing = [p for p in inst if p not in ports]
        unconn = [p for p, dr in ports.items() if dr == 'input' and p not in inst]
        print(f'{os.path.basename(s)}: shell has {len(ports)} ports; connected by the design but missing in the shell: {len(missing)}'
              + (f' {missing[:6]}...' if missing else '') + f'; shell inputs the design leaves unconnected: {len(unconn)}')
        ok = ok or not missing
    sys.exit(0 if ok else 1)


if __name__ == '__main__':
    main()
