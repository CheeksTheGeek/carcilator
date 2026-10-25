import re,sys,json
S='/root/verilator-og-reference/src/'
files=['V3AstNodeDType.h','V3AstNodeExpr.h','V3AstNodeStmt.h','V3AstNodeOther.h']
nodes={}
order=[]
for f in files:
    cur=None
    lines=open(S+f,encoding='utf8').read().split('\n')
    for i,l in enumerate(lines):
        m=re.match(r'^(class|struct)\s+(Ast\w+)\s*(VL_NOT_FINAL|final)?\s*:\s*public\s+(\w+)',l)
        if m:
            name=m.group(2)[3:]; sup=m.group(4)[3:] if m.group(4).startswith('Ast') else m.group(4)
            cur=dict(name=name,sup=sup,file=f,line=i+1,final=(m.group(3)=='final'),ops={},ptrs=[],fields=[],comments=[],aliases=[])
            nodes[name]=cur;order.append(name)
            # leading comment lines after class
            j=i+1
            while j<len(lines) and re.match(r'^\s*//',lines[j]) and '@astgen' not in lines[j]:
                cur['comments'].append(lines[j].strip()[2:].strip()); j+=1
            continue
        if not cur: continue
        m=re.match(r'^\s*//\s*@astgen\s+(.*)$',l)
        if m:
            d=re.sub(r'//.*$','',m.group(1)).strip()
            if d=='makeDfgVertex': cur['dfg']=True;continue
            w,_,r=d.partition(':=')
            w=' '.join(w.split());r=r.strip()
            if w.startswith('alias'):
                cur['aliases'].append((w[-1],r));continue
            if w=='ptr':
                nm,_,k=r.partition(':');cur['ptrs'].append((nm.strip(),k.strip()));continue
            nm,_,k=r.partition(':')
            cur['ops'][w[-1]]=(nm.strip(),k.strip())
            continue
        mm=re.match(r'^\s{4}([A-Za-z_][\w:<>,\* &]*?)\s+(m_\w+)\s*(=[^;]*|\{[^;]*\})?;',l)
        if mm and not l.strip().startswith('//') and 'return' not in l and not l.startswith('        '):
            cur['fields'].append((mm.group(1).strip(),mm.group(2)))
json.dump(dict(nodes=nodes,order=order),open('nodes.json','w'),indent=1)
print(len(nodes))
