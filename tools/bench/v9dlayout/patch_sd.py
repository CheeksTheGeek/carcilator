import sys
p = sys.argv[1] + '/c/n_top/src/main.rs'
s = open(p).read()
a = "    let (mut k, mut w) = make(ctx);\n"
if a in s and "SDBASE" not in s:
    s = s.replace(a, a + "    if std::env::var_os(\"CARC_SD_BASE\").is_some() { eprintln!(\"SDBASE {:p} {}\", std::ptr::addr_of!(w.sd), std::mem::size_of::<D0>()); }\n", 1)
    open(p, 'w').write(s)
