import re,sys
f=sys.argv[1]; s=open(f).read()
# inside *_loopN fns: drop the snapshot and converge after one pass (UPPER BOUND experiment, not semantics-preserving in general)
def fix(m):
    b=m.group(0)
    b=re.sub(r'^\s+let before = .*\n','',b,count=1,flags=re.M)
    b=re.sub(r'^(\s+)if before == .*\{',r'\1if r >= 3 {',b,count=1,flags=re.M)
    return b
s,n=re.subn(r'pub\(crate\) fn dc\d+_loop\d+\(s: &mut D0, k: &mut Kernel<World>\) \{.*?\n\}\n',fix,s,flags=re.S)
print('loops patched',n)
open(f,'w').write(s)
