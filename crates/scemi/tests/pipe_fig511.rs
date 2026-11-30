// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Every arrow label of Figure 5.11, run through the engine: the pipe is forced into the source state, one operation realises the
//! action, and the resulting state and notify must be the figure's (SCEMI-P-FIG511).

use scemi::fig511::{ROWS, expect};
use scemi::pipe::{Action, Dir, Pipe, PipeCfg, Side, State, Vis};

const CAP: usize = 8;

fn cfg(vis: Vis, thr: usize) -> PipeCfg {
    let mut c = PipeCfg::new(Dir::Input);
    c.payload_max_elements = 4;
    c.buffer_max_elements = Some(CAP);
    c.visibility_mode = if vis == Vis::Immediate { 1 } else { 2 };
    c.notification_threshold = Some(thr);
    c
}

/// Put the pipe in `from` and perform an operation that realises `action`; returns the step the engine recorded.
fn realise(vis: Vis, thr: usize, from: State, action: Action) -> scemi::pipe::Step {
    let mut p = Pipe::new(&cfg(vis, thr));
    let buf = [7u8; 16];
    let mut out = [0u8; 16];
    // the element count to start from, and the operation
    match action {
        Action::Adds | Action::AddsGe => {
            p.force(from, 2);
            p.try_send(0, 1, &buf, false);
        }
        Action::Fills => {
            p.force(from, CAP - 2);
            p.try_send(0, 2, &buf, false);
        }
        Action::SendFails => {
            // immediate / left box: 2 elements of room and 4 requested; right box in deferred and Flush accept nothing
            p.force(from, CAP - 2);
            p.try_send(0, 4, &buf, false);
        }
        Action::Flush => {
            p.force(from, 3);
            p.try_flush();
        }
        Action::Removes | Action::RemovesGe => {
            p.force(from, 5);
            p.try_receive(0, 1, &mut out);
        }
        Action::Empties => {
            p.force(from, 3);
            p.try_receive(0, 3, &mut out);
        }
        Action::RecvFails => {
            p.force(from, 2);
            p.try_receive(0, 4, &mut out);
        }
    }
    let log = p.drain_log();
    log.into_iter().next_back().expect("a step")
}

#[test]
fn every_figure_row_matches_the_engine() {
    let mut checked = 0;
    for row in ROWS {
        for vis in [Vis::Immediate, Vis::Deferred] {
            if vis == Vis::Deferred && row.modes == scemi::fig511::Modes::ImmediateOnly {
                continue;
            }
            // the ">=" actions need the FIFO threshold (1) and exist only there; the others use the default threshold
            let ge = matches!(row.action, Action::AddsGe | Action::RemovesGe);
            if ge && vis == Vis::Deferred {
                continue;
            }
            let thr = if ge { 1 } else { CAP };
            let st = realise(vis, thr, row.from, row.action);
            let want = expect(vis, row.from, row.action).expect("row in table");
            assert_eq!(st.action, Some(row.action), "{:?} {:?} {:?}: classification", vis, row.from, row.action);
            assert_eq!((st.to, st.notify), want, "{:?} {:?} {:?}", vis, row.from, row.action);
            checked += 1;
        }
    }
    // 42 rows (30 for both modes, 12 immediate only): 42 immediate runs plus the 25 both-mode rows that exist for deferred
    // visibility (the five ">=" rows cannot occur there: the threshold is BUFFER_MAX_ELEMENTS)
    assert_eq!(ROWS.len(), 42);
    assert_eq!(checked, 67);
}

#[test]
fn deferred_right_box_never_accepts_and_left_box_never_delivers() {
    for from in State::ALL {
        let mut p = Pipe::new(&cfg(Vis::Deferred, CAP));
        p.force(from, 3);
        let buf = [1u8; 8];
        let mut out = [0u8; 8];
        let sent = p.try_send(0, 1, &buf, false);
        if from.producer_side() {
            assert_eq!(sent, 1, "{from:?}");
        } else {
            assert_eq!(sent, 0, "{from:?}");
        }
        let mut q = Pipe::new(&cfg(Vis::Deferred, CAP));
        q.force(from, 3);
        let (got, _) = q.try_receive(0, 1, &mut out);
        if from.producer_side() {
            assert_eq!(got, 0, "{from:?}");
        } else {
            assert_eq!(got, 1, "{from:?}");
        }
    }
}

#[test]
fn notifies_go_to_the_other_side() {
    // the sides a notify can name: after a send the notify is for the consumer, after a receive for the producer
    let mut p = Pipe::new(&cfg(Vis::Immediate, CAP));
    let buf = [1u8; 16];
    p.try_send(0, 4, &buf, false);
    p.try_send(0, 4, &buf, false);
    p.try_send(0, 4, &buf, false); // fails: pipe full
    let log = p.drain_log();
    assert!(log.iter().all(|s| s.notify.is_none() || s.notify == Some(Side::Consumer)));
    let mut out = [0u8; 16];
    p.try_receive(0, 8, &mut out);
    p.try_receive(0, 4, &mut out);
    let log = p.drain_log();
    assert!(log.iter().all(|s| s.notify.is_none() || s.notify == Some(Side::Producer)));
}
