# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# DFI version evidence tool (docs/ref/dfi/versions.md). Reads the licensed text extracts in /mnt/ssd/carc-models-specs/dfi/ (outside git); run with python3 -I.
import re,sys,difflib
D='/mnt/ssd/carc-models-specs/dfi/'
def norm(t):
    t=re.sub(r'\d+ of \d+\s+DDR PHY Interface, Version [\d.]+','',t)
    t=t.replace('’',"'").replace('•',' ').replace('•',' ')
    t=re.sub(r'(Interface Signal Groups|Functional Use|DFI Feature Requirements|Overview|Architecture)\s','',t)
    return t.split()
def region(f,start,end,occ=0,span=6000):
    t=open(D+f+'.txt',errors='replace').read()
    idx=[m.start() for m in re.finditer(start,t)]
    i=idx[occ]
    j=t.find(end,i) if end else -1
    if j<0 or j-i>span: j=i+span
    return norm(t[i:j])
if __name__=='__main__':
    a,b,start,end=sys.argv[1:5]
    occ=int(sys.argv[5]) if len(sys.argv)>5 else 0
    occb=int(sys.argv[6]) if len(sys.argv)>6 else occ
    span=int(sys.argv[7]) if len(sys.argv)>7 else 6000
    x=region(a,start,end,occ,span); y=region(b,start,end,occb,span)
    sm=difflib.SequenceMatcher(None,x,y,autojunk=False)
    print('ratio',round(sm.ratio(),3),len(x),len(y))
    for tag,i1,i2,j1,j2 in sm.get_opcodes():
        if tag!='equal':
            print(tag,'|',' '.join(x[max(i1-3,0):i2+2])[:300],'=>',' '.join(y[max(j1-3,0):j2+2])[:300])
