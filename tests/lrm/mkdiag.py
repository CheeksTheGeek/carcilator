# usage: mkdiag.py <dir> < spec ; spec blocks: "### name expect" then source lines (expect = error | ok | ok:<substr>)
import sys, os
d = sys.argv[1]; os.makedirs(d, exist_ok=True)
name = None; buf = []; exp = None
def flush():
    if name:
        open(os.path.join(d, name + '.sv'), 'w').write('\n'.join(buf).rstrip('\n') + '\n')
        open(os.path.join(d, name + '.expect'), 'w').write(exp + '\n')
for line in sys.stdin.read().split('\n'):
    if line.startswith('### '):
        flush(); _, name, exp = line.split(' ', 2); buf = []
    else: buf.append(line)
flush()
