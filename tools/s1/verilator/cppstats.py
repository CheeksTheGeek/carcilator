import sys,glob,re,os,statistics
d=sys.argv[1]
OP=re.compile(r'<<|>>|==|!=|<=|>=|&&|\|\||[&|^+*~?!/%]|(?<!-)-(?!>)|<(?![<=])|(?<![<>-])>(?![>=])')
CALL=re.compile(r'\bVL_[A-Z0-9_]+\(')
def strip(l):
    l=re.sub(r'/\*.*?\*/','',l); l=re.sub(r'//.*','',l); l=re.sub(r'"[^"]*"','',l)
    return l
res={}
for kind,pat in (('fast',[f for f in glob.glob(d+'/*.cpp') if '__Slow' not in f and '__Dpi' not in f]),('slow',glob.glob(d+'/*__Slow.cpp'))):
    ops=calls=fn=lines=nbytes=0; sizes=[]
    for f in pat:
        cur=0
        for l in open(f,errors='replace'):
            lines+=1; nbytes+=len(l)
            if l.startswith('#'): continue
            s=strip(l)
            o=len(OP.findall(s)); c=len(CALL.findall(s)); ops+=o; calls+=c; cur+=o+c
            if l.startswith('}'): fn+=1; sizes.append(cur); cur=0
    sizes=sizes or [0]
    ss=sorted(sizes)
    print(f"{kind}: files={len(pat)} lines={lines} bytes={nbytes} ops={ops} vl_calls={calls} functions={fn} fn_ops median={statistics.median(sizes)} p90={ss[int(len(ss)*.9)]} max={max(sizes)}")
h=open(glob.glob(d+'/*___024root.h')[0]).read()
sig=re.findall(r'^\s+::(CData|SData|IData|QData)(/\*\d+:\d+\*/)?\s+\w+;',h,re.M)
wide=re.findall(r'^\s+VlWide<(\d+)>',h,re.M)
arr=re.findall(r'^\s+VlUnpacked<',h,re.M)
from collections import Counter
print('root signals',len(sig),Counter(s[0] for s in sig),'wide',len(wide),'unpacked_arrays',len(arr))
