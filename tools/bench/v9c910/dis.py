import subprocess,sys
d=open('/mnt/ssd/carc-lanes/v9-c910/probe/hello.bin','rb').read()
a,b=int(sys.argv[1],16),int(sys.argv[2],16)
hexs=' '.join('0x%02x'%x for x in d[a:b])
r=subprocess.run(['/mnt/bulk/toolchains/llvm-22/bin/llvm-mc','--disassemble','--triple=riscv64','--mattr=+c,+m,+a,+f,+d','--show-encoding'],input=hexs,capture_output=True,text=True)
print(r.stdout[:3000],r.stderr[:500])
