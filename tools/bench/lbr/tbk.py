import pickle,re,sys,collections,subprocess
br,sym=pickle.load(open(sys.argv[1],'rb')); binp=sys.argv[2]; src=sys.argv[3]
froms=set(a for a,_ in br)
mn={}
dis=subprocess.run(['objdump','-d','-j','.text','-j','.carc_cold',binp],capture_output=True,text=True).stdout
for l in dis.splitlines():
    m=re.match(r'\s+([0-9a-f]+):\t(?:[0-9a-f]{2} )+\s*(\S+)',l)
    if m:
        a=int(m.group(1),16)
        if a in froms: mn[a]=m.group(2)
def nm(sym):
    sym=sym.strip()
    if not sym.startswith('_R'): return sym
    for i in range(len(sym)-1,0,-1):
        m=re.match(r'(\d+)([A-Za-z_][A-Za-z0-9_]*)$',sym[i:])
        if m and len(m.group(2))==int(m.group(1)): return m.group(2)
    return sym
need=set()
for a,fr in sym.items():
    for f in fr:
        n=nm(f[0])
        if re.fullmatch(r'(dc|dw)\d+',n): need.add(f[1])
lines={}
with open(src,errors='replace') as fh:
    for i,l in enumerate(fh,1):
        if i in need: lines[i]=l
exec(open('kinds.py').read().split("def kind(frs):")[1].join(["def kind(frs):",""]) if False else "")
def kind(frs):
    ns=[f[0].split('<')[0] for f in frs]
    inner=ns[:-1]
    if any(n in ('ne_all','ne_range','ne_bytes') for n in inner): return 'output compare (ne_all)'
    if any(n in ('diff','diff_t') for n in inner): return 'output diff (track::diff)'
    if any(n=='snap' for n in inner): return 'output snapshot'
    if any(n=='xne' for n in inner): return 'xne'
    if any(n=='xld' for n in inner): return 'xld'
    if any(re.fullmatch(r'u\d+_\d+_f',n) for n in inner): return 'unit fast bodies'
    if any(re.fullmatch(r'u\d+_\d+',n) for n in inner): return 'unit wrappers'
    if any(n.startswith('xb_') or n in ('xbp','xbw','xflip','xb_clr','xbc') for n in inner): return 'x-bitmap ops'
    d=[x for x in frs if re.fullmatch(r'dc\d+',x[0])]
    if not d: return 'dirty walk own'
    x=d[-1]; t=lines.get(x[1],'')[x[2]-1:x[2]+60]
    if t.startswith('carcilator_rt::native::quad::xl((') or t.startswith('carcilator_rt::native::quad::xh(('): return 'cluster guard'
    if re.match(r'(s\.dm\[|\(?\(?f\d+ as u64|\(\(f|rm\d+ != 0 \|\| xf|\(rm\d+|cm\d+)',t) or 'dm[' in t[:30] or 'as u64) <<' in t[:40]: return 'epilogue marks'
    if t.startswith('xo') or 'xo' in t[:12]: return 'unknown-plane flag tests'
    return 'cluster other'
cnt=collections.Counter(); tot=0
shape=collections.Counter()
for (a,t),c in br.items():
    tot+=c
    fr=sym.get(a)
    if not fr: cnt['nosym']+=c; continue
    frs=[(nm(f[0]),f[1],f[2]) for f in fr]
    o=frs[-1][0]; oc=re.sub(r'\d+','N',o)
    m=mn.get(a,'?')
    sh='call' if m.startswith('call') else 'ret' if m.startswith('ret') else 'jmp' if m=='jmp' else 'jcc' if m.startswith('j') else m
    if re.fullmatch(r'(dw\d+|dc\d+)',o):
        k=kind(frs)
        cnt[(oc,k,sh,'fwd' if t>a else 'back')]+=c
    else:
        cnt[(oc,'-',sh,'fwd' if t>a else 'back')]+=c
print('total taken',tot)
for k,v in cnt.most_common(40): print(f'{v/tot*100:6.2f}% {k}')
agg=collections.Counter()
for k,v in cnt.items():
    agg[k[0]]+=v
print('--- by outer function class'); 
for k,v in agg.most_common(8): print(f'{v/tot*100:6.2f}% {k}')
