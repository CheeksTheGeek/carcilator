#!/usr/bin/env python3
"""layout.py GEN_LIB_RS OUT.json : byte offsets of every field of D0 (repr(C) groups) from the generated source."""
import re, sys, json
src = open(sys.argv[1]).read()
def sz(t):
    m = {'u8':(1,1),'i8':(1,1),'bool':(1,1),'u16':(2,2),'u32':(4,4),'u64':(8,8),'u128':(16,16),'i128':(16,16),'i64':(8,8),'i32':(4,4)}
    if t in m: return m[t]
    if t.startswith('Vec<'): return (24,8)
    if t.startswith('*mut'): return (8,8)
    a = re.match(r'\[(.*); (\d+)\]$', t)
    if a:
        e = sz(a.group(1)); return (e[0]*int(a.group(2)), e[1])
    raise Exception(t)
structs = {}
for m in re.finditer(r'#\[repr\(C\)\]\npub struct (D0\w*) \{\n(.*?)\n\}', src, re.S):
    f = []
    for l in m.group(2).splitlines():
        n, t = l.strip().removeprefix('pub ').split(': ', 1)
        f.append((n, t.rstrip(',')))
    structs[m.group(1)] = f
# the top struct may not be repr(C) in older gens: check
cache = {}
def size_of(name):
    if name in cache: return cache[name][:2]
    off = 0; al = 1; out = []
    for n, t in structs[name]:
        if t in structs:
            s, a = size_of(t); sub = cache[t][2]
        else:
            s, a = sz(t); sub = None
        off = (off + a - 1)//a*a
        out.append((n, t, off, s, sub))
        off += s; al = max(al, a)
    tot = (off + al - 1)//al*al
    cache[name] = (tot, al, out)
    return tot, al
size_of('D0')
flat = []
def walk(name, base, path):
    for n, t, off, s, sub in cache[name][2]:
        if sub is not None: walk(t, base+off, path+n+'.')
        else: flat.append((base+off, s, path+n, t))
walk('D0', 0, '')
json.dump({'size': cache['D0'][0], 'fields': flat}, open(sys.argv[2], 'w'))
print('D0 size', cache['D0'][0], 'fields', len(flat))
