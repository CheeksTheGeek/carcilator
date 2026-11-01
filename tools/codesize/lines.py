import sys,re,collections
txt=open(sys.argv[1]).read()
blocks=txt.split('\n\n')
c=collections.Counter(); cb=collections.Counter()
for b in blocks:
    if not re.search(r'fn u\d+_\d+\(',b): continue
    for l in b.split('\n'):
        if l.startswith('#[') or l.startswith('pub fn') or l in('{','}'): k='scaffold'
        elif re.match(r'let (mut )?v\d+: \w+ = 0x[0-9a-f]+\w*;$',l): k='let const'
        elif re.match(r'let (mut )?v\d+: \w+ = 0;$',l): k='let zero-init'
        elif re.match(r'let (mut )?v\d+: \w+ = s\.v\d+;$',l): k='let load field'
        elif re.match(r'let (mut )?v\d+: \w+ = ',l): k='let expr'
        elif l.startswith('s.'): k='store s.'
        elif l.startswith('return'): k='return'
        else: k='other:'+re.sub(r'\d+','N',l)[:30]
        c[k]+=1; cb[k]+=len(l)+1
tb=sum(cb.values())
for k,v in cb.most_common(25): print(f"{k:45s} lines {c[k]:8d} bytes {v:9d} {100*v/tb:5.1f}%")
