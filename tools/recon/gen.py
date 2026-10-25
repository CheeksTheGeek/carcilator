import json,re
d=json.load(open('nodes.json'));n=d['nodes'];order=d['order']
kids={}
for k in order: kids.setdefault(n[k]['sup'],[]).append(k)
def opstr(v):
    out=[]
    for i in '1234':
        if i in v['ops']:
            nm,k=v['ops'][i]
            m=re.match(r'^(Optional|List)\[(.*)\]$',k)
            mon,ty=(m.group(1),m.group(2)) if m else ('',k)
            ty=ty.replace('Ast','')
            tag={'List':'LIST','Optional':'opt','':'1'}[mon]
            out.append(f"op{i} `{nm}`:{ty}[{tag}]")
    for i,a in v['aliases']: out.append(f"op{i} alias `{a}`")
    return '; '.join(out)
def line(k,depth):
    v=n[k]
    kind='abstract' if k in kids else 'node'
    s='  '*depth+f"- **{k}**"+(' (abs)' if k in kids else '')
    o=opstr(v)
    if o: s+=' | '+o
    if v['ptrs']: s+=' | ptr: '+', '.join(f"{a[2:]}:{b.replace('Ast','')}" for a,b in v['ptrs'])
    fl=[f"{t} {m[2:]}" for t,m in v['fields']]
    if fl: s+=' | fields: '+', '.join(fl)
    c=' '.join(v['comments'])[:140]
    if c: s+=' | '+c
    return s
def walk(k,depth,out):
    out.append(line(k,depth))
    for c in kids.get(k,[]): walk(c,depth+1,out)
secs={}
for top in kids['Node']:
    out=[];walk(top,0,out);secs[top]=out
json.dump(secs,open('secs.json','w'))
for t,o in secs.items(): print(t,len(o))
