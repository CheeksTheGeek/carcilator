// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host programs of the pipe example (`rtl/scemi/tb_pipe.sv`): Rust tests that stream messages through the SCE-MI pipes of the
//! two transactors and check the engine's results.
//!
//! `+SCEMI_HOST=<a,b,...>` selects the programs (default `a,b`); `+SCEMI_N=<n>` the messages per program (default 40);
//! `+SCEMI_SEED=<n>`.
//!
//! * `a`: two **host threads** (the thread-aware blocking API of 5.8.4): a producer streams messages into the deferred, clocked
//!   `tb.xa.req` pipe with the blocking `send` (a message is one `send` of up to 37 words with eom, the HDL side reads it 4 words
//!   at a time) and flushes at the end; a consumer receives each `{crc, len, sum}` result with the blocking `receive` from
//!   `tb.xa.rsp` (eom autoflush on, so the HDL side's blocking send returns when the host has taken the result).
//! * `b`: a **callback driven** host (the thread-neutral API of 5.8.5 with notify callbacks) on the unclocked fifo pipes of
//!   `tb.xb`: `try_send` / `try_receive` from notify callbacks, one word per HDL receive.
//! * misuse programs, each of which must be reported by its rule (the checker's negatives under a real simulation):
//!   `dir` (SCEMI-P-DIR), `handle` (SCEMI-P-HANDLE), `args` (SCEMI-P-ARG-COUNT), `udata` (SCEMI-P-USER-DATA),
//!   `cbclear` (SCEMI-P-CB-CLEAR).
//!
//! Output: `SCEMI PIPE E2E PASS <prog> ...` or `SCEMI PIPE E2E FAIL <prog> ...` per program.

use crate::glue;
use scemi::host::{Cosim, HostCtx, HostPipe};
use std::sync::{Arc, Mutex};

/// CRC-32 (IEEE 802.3, reflected) over the little endian bytes of `words`.
pub fn crc32(words: &[u32]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for w in words {
        for b in w.to_le_bytes() {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
    }
    !crc
}

/// What the engine must report for a message: `(crc, len, sum)`.
pub fn expected(words: &[u32]) -> (u32, u32, u32) {
    (crc32(words), words.len() as u32, words.iter().fold(0u32, |a, w| a.wrapping_add(*w)))
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// The messages of a program: `n` messages of 1..=37 words (`+SCEMI_MAXLEN=<n>` lowers the limit).
pub fn messages(n: usize, seed: u64) -> Vec<Vec<u32>> {
    let maxlen = plusarg("SCEMI_MAXLEN").and_then(|v| v.parse::<u64>().ok()).unwrap_or(37).max(1);
    messages_max(n, seed, maxlen)
}

/// `n` messages of 1..=`maxlen` words.
pub fn messages_max(n: usize, seed: u64, maxlen: u64) -> Vec<Vec<u32>> {
    let mut r = Rng(seed);
    (0..n)
        .map(|_| {
            let len = 1 + (r.next() % maxlen) as usize;
            (0..len).map(|_| r.next() as u32 ^ ((r.next() as u32) << 16)).collect()
        })
        .collect()
}

fn plusarg(name: &str) -> Option<String> {
    let key = format!("+{name}=");
    std::env::args().find_map(|a| a.strip_prefix(&key).map(str::to_string))
}

fn bytes_of(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn words_of(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// Shared result of one program: mismatch lines and the number of results seen.
#[derive(Default)]
struct Score {
    fails: Vec<String>,
    results: usize,
}

/// The outcome lines of the host programs of this process (also printed), for tests.
static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The `SCEMI PIPE E2E ...` lines printed so far.
pub fn outcome_lines() -> Vec<String> {
    LOG.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn say(line: String) {
    println!("{line}");
    LOG.lock().unwrap_or_else(|e| e.into_inner()).push(line);
}

fn finish_program(name: &str, score: &Mutex<Score>, n: usize, words: usize) {
    let s = score.lock().unwrap_or_else(|e| e.into_inner());
    if s.fails.is_empty() && s.results == n {
        say(format!("SCEMI PIPE E2E PASS {name}: {n} messages, {words} words, every crc/len/sum as expected"));
    } else {
        for f in s.fails.iter().take(10) {
            say(format!("SCEMI PIPE E2E FAIL {name}: {f}"));
        }
        say(format!("SCEMI PIPE E2E FAIL {name}: {} result(s) of {n}, {} mismatch(es)", s.results, s.fails.len()));
    }
    glue::host_done();
}

fn check_result(score: &Mutex<Score>, name: &str, k: usize, got: (u32, u32, u32), want: (u32, u32, u32)) {
    let mut s = score.lock().unwrap_or_else(|e| e.into_inner());
    s.results += 1;
    if got != want {
        s.fails.push(format!("{name} message {k}: got crc/len/sum {got:08x?}, want {want:08x?}"));
    }
}

/// Program `a`: two host threads on the deferred clocked pipes of `tb.xa`.
fn program_a(cosim: &mut Cosim, n: usize, seed: u64) {
    let msgs = Arc::new(messages(n, seed));
    let score = Arc::new(Mutex::new(Score::default()));
    let words: usize = msgs.iter().map(Vec::len).sum();
    let m1 = Arc::clone(&msgs);
    // +SCEMI_A_SLOW=<ps>: wait that long of simulation time after each message (with +SCEMI_MAXLEN below the pipe depth of 16 the
    // elements then sit invisible in the deferred pipe while the HDL side polls)
    let gap = plusarg("SCEMI_A_SLOW").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    cosim.spawn("a_producer", move |ctx: &HostCtx| {
        let req = ctx.pipe("tb.xa.req").expect("tb.xa.req");
        assert_eq!(req.bytes_per_element(), 4);
        assert!(req.is_input());
        for m in m1.iter() {
            req.send(m.len(), &bytes_of(m), true).expect("send");
            if gap > 0 {
                ctx.sleep_ps(gap);
            }
        }
        // deferred visibility: the tail of the stream stays invisible to the HDL side until the pipe fills or is flushed
        req.flush().expect("flush");
    });
    let (m2, s2) = (Arc::clone(&msgs), Arc::clone(&score));
    cosim.spawn("a_consumer", move |ctx: &HostCtx| {
        let rsp = ctx.pipe("tb.xa.rsp").expect("tb.xa.rsp");
        rsp.set_eom_auto_flush(true);
        let mut out = vec![0u8; 12];
        for (k, m) in m2.iter().enumerate() {
            let (valid, eom) = rsp.receive(3, &mut out).expect("receive");
            if valid != 3 || !eom {
                s2.lock().unwrap_or_else(|e| e.into_inner()).fails.push(format!("message {k}: receive gave {valid} elements, eom {eom}"));
            }
            let w = words_of(&out);
            check_result(&s2, "a", k, (w[0], w[1], w[2]), expected(m));
        }
        finish_program("a", &s2, m2.len(), words);
    });
}

/// Program `b`: callback driven, on the fifo pipes of `tb.xb`.
fn program_b(cosim: &mut Cosim, n: usize, seed: u64) {
    struct State {
        msgs: Vec<Vec<u32>>,
        /// Next message to send and the next element of it.
        mi: usize,
        off: usize,
        /// Next result expected.
        ri: usize,
    }
    let world = Arc::clone(cosim.world());
    let msgs = messages(n, seed ^ 0x55);
    let words: usize = msgs.iter().map(Vec::len).sum();
    let st = Arc::new(Mutex::new(State { msgs, mi: 0, off: 0, ri: 0 }));
    let score = Arc::new(Mutex::new(Score::default()));
    let req = HostPipe::bind(&world, "tb.xb.reqb").expect("tb.xb.reqb");
    let rsp = HostPipe::bind(&world, "tb.xb.rspb").expect("tb.xb.rspb");

    // send as much as the pipe takes: one element per try_send call; a refused element stays pending until the next notify
    let pump = {
        let (st, req) = (Arc::clone(&st), req.clone());
        Arc::new(move || loop {
            let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
            if s.mi >= s.msgs.len() {
                return;
            }
            let (mi, off) = (s.mi, s.off);
            let m = &s.msgs[mi];
            let last = off + 1 == m.len();
            let el = m[off].to_le_bytes();
            match req.try_send(0, 1, &el, last) {
                Ok(1) => {
                    s.off += 1;
                    if last {
                        s.mi += 1;
                        s.off = 0;
                    }
                }
                _ => return,
            }
        })
    };
    let drain = {
        let (st, rsp, score) = (Arc::clone(&st), rsp.clone(), Arc::clone(&score));
        Arc::new(move || loop {
            let mut out = vec![0u8; 12];
            let (got, _eom) = rsp.try_receive(0, 3, &mut out).unwrap_or((0, false));
            if got < 3 {
                // a refused receive leaves a pending receive: the next result notifies us again
                return;
            }
            let w = words_of(&out);
            let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
            let k = s.ri;
            s.ri += 1;
            if k < s.msgs.len() {
                check_result(&score, "b", k, (w[0], w[1], w[2]), expected(&s.msgs[k]));
            }
            if s.ri == s.msgs.len() {
                drop(s);
                finish_program("b", &score, st.lock().unwrap_or_else(|e| e.into_inner()).msgs.len(), words);
                return;
            }
        })
    };
    let p2 = Arc::clone(&pump);
    req.on_notify(0, move || p2());
    let d2 = Arc::clone(&drain);
    rsp.on_notify(0, move || d2());
    // establish the pending receive of the C side (5.8.5.2.3): the first result then notifies
    drain();
}

/// The misuse programs: each makes one API error the checker reports by its rule.
fn program_misuse(cosim: &mut Cosim, which: &str) {
    let world = Arc::clone(cosim.world());
    match which {
        "dir" => {
            let p = HostPipe::bind(&world, "tb.xb.reqb").expect("pipe");
            let mut out = [0u8; 8];
            let _ = p.try_receive(0, 1, &mut out);
        }
        "handle" => {
            let _ = HostPipe::bind(&world, "tb.nowhere.p");
        }
        "args" => {
            let p = HostPipe::bind(&world, "tb.xb.reqb").expect("pipe");
            let _ = p.try_send(0, 0, &[0u8; 4], false);
        }
        "udata" => {
            let h = world.c_handle("tb.xb.reqb").expect("pipe");
            let _ = world.put_user_data(h, 1, 0);
        }
        "cbclear" => {
            let p = HostPipe::bind(&world, "tb.xb.reqb").expect("pipe");
            let cb = p.on_notify(0, || {});
            let _ = p.clear_notify(cb);
            let _ = p.clear_notify(cb);
        }
        other => println!("SCEMI PIPE E2E FAIL: unknown host program `{other}`"),
    }
}

/// The setup function of the pipe example testbench (`scemi_carc::scemi_dpi_core!(scemi_carc::hosts::setup)`).
pub fn setup(cosim: &mut Cosim) {
    let progs = plusarg("SCEMI_HOST").unwrap_or_else(|| "a,b".to_string());
    let n = plusarg("SCEMI_N").and_then(|v| v.parse().ok()).unwrap_or(40usize);
    let seed = plusarg("SCEMI_SEED").and_then(|v| v.parse().ok()).unwrap_or(1u64);
    let mut expect = 0;
    let mut callback_progs: Vec<String> = Vec::new();
    for p in progs.split(',').filter(|p| !p.is_empty()) {
        match p {
            "a" => {
                program_a(cosim, n, seed);
                expect += 1;
            }
            "b" => {
                callback_progs.push("b".to_string());
                expect += 1;
            }
            other => callback_progs.push(other.to_string()),
        }
    }
    glue::expect_hosts(expect);
    // programs that run on the simulator thread need the pipes registered (SV `initial` blocks, after this setup): they start at
    // the first service, with the registry populated and the C-side notifies not yet delivered
    glue::at_start(move |cosim: &mut Cosim| {
        for p in &callback_progs {
            match p.as_str() {
                "b" => program_b(cosim, n, seed),
                other => program_misuse(cosim, other),
            }
        }
    });
}
