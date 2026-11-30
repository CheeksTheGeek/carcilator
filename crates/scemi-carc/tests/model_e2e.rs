// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host programs of the pipe example against a software model of the transactors: the same glue functions the Carcilator
//! DPI wrappers call (`scemi_carc::glue`), with the SystemVerilog side replaced by Rust (own test binary: the glue is global).
//! It exercises the host programs, the registry, the checker and the hand-off to the host threads without a simulator.

use scemi_carc::{glue, hosts};
use std::collections::VecDeque;

/// One transactor of the example: collects a message from its request pipe, answers with `{crc, len, sum}`.
struct Xactor {
    req: i32,
    rsp: i32,
    max_recv: i32,
    clocked: bool,
    words: Vec<u32>,
    results: VecDeque<[u32; 3]>,
}

impl Xactor {
    fn tick(&mut self, t: u64) {
        let (got, bytes, eom, _) = glue::hdl_try_receive(self.req, t, 0, self.max_recv);
        if !self.clocked {
            glue::dispatch(self.req, t);
        }
        for i in 0..got as usize {
            self.words.push(u32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]));
        }
        if eom {
            let (crc, len, sum) = hosts::expected(&self.words);
            self.results.push_back([crc, len, sum]);
            self.words.clear();
        }
        if !self.results.is_empty() && glue::hdl_can_send(self.rsp, t) >= 3 {
            let r = self.results.pop_front().unwrap();
            let mut data = vec![0u8; scemi_carc::WIRE_BYTES];
            for (i, w) in r.iter().enumerate() {
                data[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
            }
            assert_eq!(glue::hdl_try_send(self.rsp, t, 0, 3, &data, true), 3);
            glue::dispatch(self.rsp, t);
        }
        glue::dispatch(self.req, t);
    }
}

#[test]
fn host_programs_pass_against_a_software_transactor() {
    // registration, as the SV initial blocks do (dir, bytes per element, payload max, buffer max, visibility, threshold, clocked)
    let ra = glue::pipe_register("top.tb.xa.req", 1, 4, 4, 16, 2, 0, 1);
    let sa = glue::pipe_register("top.tb.xa.rsp", 0, 4, 4, 16, 2, 0, 1);
    let rb = glue::pipe_register("top.tb.xb.reqb", 1, 4, 2, 8, 1, 1, 0);
    let sb = glue::pipe_register("top.tb.xb.rspb", 0, 4, 4, 8, 1, 1, 0);
    glue::init(hosts::setup);
    let mut a = Xactor { req: ra, rsp: sa, max_recv: 4, clocked: true, words: vec![], results: VecDeque::new() };
    let mut b = Xactor { req: rb, rsp: sb, max_recv: 1, clocked: false, words: vec![], results: VecDeque::new() };
    let mut t = 0u64;
    let mut done_at = None;
    for _ in 0..20000 {
        t += 10_000;
        glue::service(t);
        a.tick(t);
        b.tick(t);
        if glue::poll_done() == 1 {
            done_at = Some(t);
            break;
        }
    }
    assert!(done_at.is_some(), "the host programs did not finish: {:?}", hosts::outcome_lines());
    glue::finish(t);
    let lines = hosts::outcome_lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().all(|l| l.starts_with("SCEMI PIPE E2E PASS")), "{lines:?}");
    assert_eq!(glue::violation_total(), 0);
}
