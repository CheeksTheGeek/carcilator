// Port of t/t_leak.cpp: models are made and destroyed in a loop and process memory must not
// grow. Reads VmSize from /proc/self/stat as the C++ does.
use crate::{Dut, Env};

fn get_memory_usage() -> u64 {
    // Field 23 of /proc/self/stat is vsize in bytes.
    std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| {
            let rest = s.rsplit_once(')')?.1.to_owned();
            // After the command name: state is field 3, so vsize (field 23) is index 20.
            rest.split_whitespace().nth(20)?.parse().ok()
        })
        .unwrap_or(0)
}

fn make_and_destroy<M: Dut>() {
    let ctx = carcilator_rt::ContextRef::new();
    let mut topp = M::new(&ctx);
    topp.eval();
    topp.set_bool("clk", true);
    while !ctx.got_finish() {
        ctx.time_inc(5);
        let c = topp.get_bool("clk");
        topp.set_bool("clk", !c);
        topp.eval();
    }
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    // Warmup phase
    for _ in 0..10 {
        make_and_destroy::<M>();
    }
    let first = get_memory_usage();
    env.printf(&format!("Memory size {first} bytes\n"));
    let loops = 10;
    for _ in 0..loops {
        make_and_destroy::<M>();
    }
    let leaked = get_memory_usage().saturating_sub(first);
    if leaked > 64 * 1024 {
        env.printf(&format!(
            "Leaked {leaked} bytes, or ~ {} bytes/construt\n",
            leaked / loops
        ));
        let ctx = env.default_ctx();
        env.fatal(&ctx, "t_leak.cpp", 78, "Leaked memory\n");
    }
    env.printf("*-* All Finished *-*\n");
    0
}
