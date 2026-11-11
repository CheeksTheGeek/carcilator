import re,sys,collections
M=sys.argv[1]
txt=open(M).read()
blocks=re.findall(r"'u(\d+): \{\n(.*?)\nbreak 'u\1;\n\}",txt,re.S)
print(len(blocks))
c=collections.Counter()
ex={}
for n,b in blocks:
    lines=[l for l in b.split('\n') if not re.match(r'let v\d+: u\d+ = 0x[0-9a-f]+u\d+;$',l)]
    # drop unused consts
    s='\n'.join(lines)
    s=re.sub(r'0x[0-9a-f]+','C',s)
    s=re.sub(r'\bv\d+\b','v',s)
    s=re.sub(r'\bg\d+\b','g',s)
    s=re.sub(r'\bfv?\d+\b','f',s)
    s=re.sub(r'\bu(8|16|32|64|128)\b','uK',s)
    s=re.sub(r'\d+','N',s)
    c[s]+=1
    ex.setdefault(s,b)
tot=sum(c.values())
for s,k in c.most_common(int(sys.argv[2])):
    print('=====',k, '%.1f%%'%(100*k/tot)); print(s)
