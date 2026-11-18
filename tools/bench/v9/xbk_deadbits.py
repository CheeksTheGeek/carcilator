import re,sys,glob,collections
txt=''.join(open(f,errors='replace').read() for f in glob.glob('n_c*/src/lib.rs')+['n_top/src/main.rs'])
# xbp sites
xbp=re.findall(r'xbp\(s, (\d+),',txt); xbc=re.findall(r'xbc\(s, (\d+)\)',txt)
print('xbp sites',len(xbp),'distinct bits',len(set(xbp)),'xbc',len(xbc))
# sets
m=re.search(r'static XFO: \[u32; \d+\] = \[([^\]]*)\]',txt); XFO=list(map(int,m.group(1).split(',')))
m=re.search(r'static XFL: \[u32; \d+\] = \[([^\]]*)\]',txt); XFL=m.group(1).split(',')
m=re.search(r'static XF4: \[\[u32; (\d+)\]; (\d+)\] = \[(.*?)\];\n',txt,re.S)
print('XFO',len(XFO),'nbits',len(XFO)-1, 'XF4' , bool(m) and (m.group(1),m.group(2)))
nbits=len(XFO)-1
fan=int(m.group(1)) if m else 0
rows=[]
if m:
    rows=re.findall(r'\[([^\]]*)\]',m.group(3))
nolist=0; nofan=0; dead=set()
n_in_sets=[0]*nbits
for b in range(nbits):
    l=XFO[b+1]-XFO[b]
    f=0
    if rows:
        ent=[int(x) for x in rows[b].split(',')]
        # sentinel = nothing? find sentinel value = max
        f=len(ent)
    n_in_sets[b]=l
print('bits with empty overflow list',sum(1 for b in range(nbits) if XFO[b+1]==XFO[b]))
# direct tests s.xb[W] & 0xM
tested=set()
for w,mk in re.findall(r's\.xb\[(\d+)\] & (0x[0-9a-f]+)',txt):
    v=int(mk,16)
    if v&(v-1)==0: tested.add(int(w)*8+v.bit_length()-1)
    else:
        for i in range(8):
            if v>>i&1: tested.add(int(w)*8+i)
print('directly tested bits (single/masked)',len(tested))
print('total bits',nbits)
used=set(int(x) for x in set(xbp))
print('bits written by xbp not in any list & not tested:',len([b for b in used if b<nbits and XFO[b+1]==XFO[b] and b not in tested]))
allv=[int(x) for r in rows for x in r.split(',')]
sent=max(allv); print('sentinel',sent, 'cx len?', re.findall(r'cx: \[[a-z0-9]+; (\d+)\]',txt)[:2])
dead=[]
for b in range(nbits):
    ent=[int(x) for x in rows[b].split(',')]
    if all(e==sent for e in ent) and XFO[b+1]==XFO[b] and b not in tested: dead.append(b)
print('dead bits',len(dead))
ds=set(dead)
print('xbp sites on dead bits',sum(1 for x in xbp if int(x) in ds),'of',len(xbp))
print('xbc on dead',sum(1 for x in xbc if int(x) in ds))
