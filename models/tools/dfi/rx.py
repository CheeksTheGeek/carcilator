# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# DFI version evidence tool (docs/ref/dfi/versions.md). Reads the licensed text extracts in /mnt/ssd/carc-models-specs/dfi/ (outside git); run with python3 -I.
import re,sys
D='/mnt/ssd/carc-models-specs/dfi/'
V=['2.0','2.1.1','3.0','3.1','4.0','5.0','5.1','5.2','6.0.1']
F={'2.0':'d20','2.1.1':'d211','3.0':'d30','3.1':'d31','4.0':'d40','5.0':'d50','5.1':'d51','5.2':'d52','6.0.1':'d60'}
def norm(t):
    t=re.sub(r'\d+ of \d+\s+DDR PHY Interface, Version [\d.]+','',t)
    t=t.replace('’',"'").replace('•',' ').replace('‘',"'")
    t=re.sub(r'\s+',' ',t)
    t=re.sub(r'(?<=[a-z])- (?=[a-z])','-',t)   # "de- asserts" -> "de-asserts"
    return t.lower()
T={v:norm(open(D+F[v]+'.txt',errors='replace').read()) for v in V}
if __name__=='__main__':
    print('%-16s %s'%('rule',' '.join('%5s'%v for v in V)))
    for l in open(sys.argv[1]):
        if not l.strip() or l.startswith('#'): continue
        rid,rx=l.rstrip('\n').split('|',1)
        row=[]
        for v in V:
            n=len(re.findall(rx.lower(),T[v]))
            row.append('%5s'%(n if n else '.'))
        print('%-16s %s'%(rid,' '.join(row)))
