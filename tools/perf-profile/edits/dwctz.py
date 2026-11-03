import re,sys
f=sys.argv[1]; s=open(f).read()
pat=re.compile(r'(pub\(crate\) fn dw(\d+)\(s: &mut D0, k: &mut Kernel<World>\) \{\n)  while s\.dm\[\2\] != 0 \{\n((?:    if s\.dm\[\2\] & 0x[0-9a-f]+u64 != 0 \{ s\.dm\[\2\] &= !0x[0-9a-f]+u64; \w+\(s, k\); \}\n)+)  \}\n\}\n')
def rep(m):
    n=m.group(2); arms=[]
    for l in m.group(3).strip().split('\n'):
        mm=re.match(r'\s*if s\.dm\[\d+\] & 0x([0-9a-f]+)u64 != 0 \{ s\.dm\[\d+\] &= !0x[0-9a-f]+u64; (\w+)\(s, k\); \}',l)
        b=int(mm.group(1),16).bit_length()-1
        arms.append(f'            {b} => {mm.group(2)}(s, k),')
    return (m.group(1)+f'''  let mut from: u32 = 0;
  loop {{
    let w = s.dm[{n}];
    let m = if from >= 64 {{ 0 }} else {{ w & (!0u64 << from) }};
    if m == 0 {{
        if w == 0 {{ break; }}
        from = 0;
        continue;
    }}
    let b = m.trailing_zeros();
    s.dm[{n}] &= !(1u64 << b);
    match b {{
{chr(10).join(arms)}
            _ => {{}}
    }}
    from = b + 1;
  }}
}}
''')
s,n=pat.subn(rep,s)
print('dw rewritten',n)
open(f,'w').write(s)
