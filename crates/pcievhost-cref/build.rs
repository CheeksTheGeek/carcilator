//! Compiles the leaf C modules of the oracle tree (`PCIEVHOST_C_SRC`, default the oracle worktree) into one static library.
use std::path::PathBuf;
use std::process::Command;

const FILES: &[&str] = &[
    "codec", "pcicrc32", "codec_gen3", "framing_gen3", "codec_si", "si_channel", "si_eq", "si_noise", "si_pam4", "si_ssc",
    "si_margin", "si_com", "si_stateye", "si_compliance", "si_gen7", "fec", "flit", "flit6_codec", "flit_stream", "gen6_flit",
    "gen6_nego",
];

fn main() {
    let src = PathBuf::from(std::env::var("PCIEVHOST_C_SRC").unwrap_or_else(|_| "/root/lab/pcievhost-oracle/src".into()));
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let mut objs = Vec::new();
    let inc = ["-I", src.to_str().unwrap(), "-I", "/root/lab/vproc/code", "-I", "/usr/share/verilator/include/vltstd"];
    let mut compile = |c: PathBuf, name: &str| {
        let o = out.join(format!("{name}.o"));
        let st = Command::new("gcc").args(["-O1", "-fPIC", "-c"]).args(inc).arg(&c).arg("-o").arg(&o).status().expect("gcc");
        assert!(st.success(), "gcc failed on {}", c.display());
        println!("cargo:rerun-if-changed={}", c.display());
        objs.push(o);
    };
    for f in FILES {
        compile(src.join(format!("{f}.c")), f);
    }
    // header-only C (static inline functions) and the symbols the modules expect from VProc/PLI
    compile(here.join("c/shims.c"), "shims");
    // constructor that builds the lazily initialised constant tables before main (needs the whole-archive link below)
    compile(here.join("c/init.c"), "init");
    let lib = out.join("libpcievhost_cref.a");
    let _ = std::fs::remove_file(&lib);
    let st = Command::new("ar").arg("rcs").arg(&lib).args(&objs).status().expect("ar");
    assert!(st.success());
    println!("cargo:rustc-link-search=native={}", out.display());
    // whole-archive: init.o is referenced by nothing, so a plain static link would drop its constructor
    println!("cargo:rustc-link-lib=static:+whole-archive=pcievhost_cref");
    println!("cargo:rustc-link-lib=m");
    println!("cargo:rerun-if-changed=c/shims.c");
    println!("cargo:rerun-if-changed=c/init.c");
}
