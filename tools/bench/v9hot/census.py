#!/usr/bin/env python3
# census.py OUT.tsv lib.rs... : one row per top-level fn: crate name class bytes normhash normhash_fields
import re,sys,hashlib,os
out=sys.argv[1]
hdr=re.compile(r'^(?:pub(?:\(crate\))? )?(?:unsafe )?fn (\w+)',re.M)
def cls(n):
    for pat,c in ((r'^dc\d+_x$','dc_x'),(r'^dc\d+$','dc'),(r'^dw\d+$','dw'),(r'^cra\d+_\d+$','cra'),(r'^crun\d*$','crun'),(r'^u\d+_\d+_s$','us'),(r'^u\d+_\d+_f$','uf'),(r'^u\d+_\d+$','u'),(r'^u\d+_\d+_(qn|qx|q)$','uq'),(r'^shs\d+$','shs')):
        if re.match(pat,n): return c
    return 'other'
ND=re.compile(r'\b0x[0-9a-fA-F_]+|\d+')
FLD=re.compile(r's\.(?:g\d+\.)?[a-z]*\d+')
LOC=re.compile(r'\b(v|f|rb|b|bq|ch|l|ux|np)\d+\b')
o=open(out,'w')
for fn in sys.argv[2:]:
    cr=fn.split('/')[-3]
    t=open(fn,errors='replace').read()
    ms=list(hdr.finditer(t))
    for i,m in enumerate(ms):
        end=ms[i+1].start() if i+1<len(ms) else len(t)
        body=t[m.start():end]
        # strip trailing attribute lines / blanks
        lines=body.rstrip('\n').split('\n')
        while lines and (lines[-1].startswith('#[') or not lines[-1].strip()): lines.pop()
        b='\n'.join(lines)
        n=m.group(1); c=cls(n)
        h1=hashlib.md5(ND.sub('N',b[b.index('{'):] if '{' in b else b).encode()).hexdigest()[:12]
        # fields only: replace field paths with FLD, keep other digits
        b2=FLD.sub('FLD',b[b.index('{'):] if '{' in b else b)
        b2=LOC.sub(r'\1N',b2)
        h2=hashlib.md5(b2.encode()).hexdigest()[:12]
        o.write(f'{cr}\t{n}\t{c}\t{len(b)}\t{h1}\t{h2}\n')
