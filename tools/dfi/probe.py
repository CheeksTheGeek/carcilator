# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# DFI version evidence tool (docs/ref/dfi/versions.md). Reads the licensed text extracts in /mnt/ssd/carc-models-specs/dfi/ (outside git); run with python3 -I.
import re,sys
D='/mnt/ssd/carc-models-specs/dfi/'
V={'2.0':'d20','2.1.1':'d211','3.0':'d30','3.1':'d31','4.0':'d40','5.0':'d50','5.1':'d51','5.2':'d52','6.0.1':'d60'}
T={k:open(D+v+'.txt',errors='replace').read() for k,v in V.items()}
P=sys.argv[1:]
print('%-24s'%'probe'+' '.join('%6s'%k for k in V))
for p in P:
    print('%-24s'%p+' '.join('%6d'%len(re.findall(p,T[k])) for k in V))
