// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sideband behaviour of a Re-timer (USB4 Re-Timer Specification 2.0, 4.1.1.4): Re-timer Index assignment by Broadcast RT Transactions and the handling of
//! Addressed RT Commands / Responses, at Transaction level. The lane behaviour of a Re-timer (CL_WAKE, forwarding of Ordered Sets, clock switch) is not modelled
//! (README 11); `CheckCfg::retimers` only tells the line checker that Re-timers are on the Link.

use crate::rules::Rule;
use crate::sb::{self, SbRegs, Txn};

/// Which USB4 Port of the Re-timer a Transaction is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Router,
    Cable,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Router => Side::Cable,
            Side::Cable => Side::Router,
        }
    }
}

/// What the Re-timer does with a Transaction: send `txn` out of the Port `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Out {
    pub to: Side,
    pub txn: Txn,
}

/// Fault ids of the model (rules U4L-X1, U4L-X2).
pub mod fault {
    /// Broadcast RT forwarded with the Index of the Transaction unchanged (X1).
    pub const NO_INC: u32 = 1;
    /// Broadcast RT forwarded with the Index incremented by two (X1).
    pub const INC2: u32 = 2;
    /// An Addressed RT Command with a foreign Index is not forwarded (X2).
    pub const NO_FWD: u32 = 3;
    /// An Addressed RT Command with Index 0 is forwarded as well as answered (X2).
    pub const FWD_OWN: u32 = 4;
    /// An Addressed RT Response with Index 0 is forwarded instead of consumed (X2).
    pub const FWD_RESP0: u32 = 5;
}

#[derive(Clone, Debug)]
pub struct Retimer {
    pub on_board: bool,
    pub fault: u32,
    pub rf_index: Option<u8>,
    pub cf_index: Option<u8>,
    pub regs: SbRegs,
}

impl Retimer {
    pub fn new(on_board: bool) -> Retimer {
        Retimer { on_board, fault: 0, rf_index: None, cf_index: None, regs: SbRegs::new(0x1234, 0x5678, 0) }
    }

    fn index_of(&self, side: Side) -> Option<u8> {
        match side {
            Side::Router => self.rf_index,
            Side::Cable => self.cf_index,
        }
    }

    /// A Transaction received on the USB4 Port `side`.
    pub fn on_txn(&mut self, side: Side, tx: &Txn) -> Vec<Out> {
        match tx {
            Txn::Rt { stx, data } if stx & 0x20 != 0 => {
                // Broadcast RT: increment the Index, store it as the Index of the receiving Port, forward
                let idx = (stx >> 1) & 0xF;
                let inc = match self.fault {
                    fault::NO_INC => 0,
                    fault::INC2 => 2,
                    _ => 1,
                };
                let new = (idx + inc) & 0xF;
                match side {
                    Side::Router => self.rf_index = Some(idx + 1),
                    Side::Cable => self.cf_index = Some(idx + 1),
                }
                let nstx = (stx & !0x1E) | (new << 1);
                vec![Out { to: side.other(), txn: Txn::Rt { stx: nstx, data: data.clone() } }]
            }
            Txn::Rt { stx, data } if stx & 1 == 1 => {
                // Addressed RT Command
                let idx = (stx >> 1) & 0xF;
                let mine = idx == 0 || self.index_of(side) == Some(idx);
                let may_answer = idx == 0 || side == Side::Router || !self.on_board;
                if mine && may_answer {
                    let r = self.regs.process(data);
                    let mut v = vec![Out { to: side, txn: Txn::Rt { stx: sb::stx_rt(idx, false), data: r.data } }];
                    if idx == 0 && self.fault == fault::FWD_OWN {
                        v.push(Out { to: side.other(), txn: tx.clone() });
                    }
                    v
                } else if mine {
                    vec![]
                } else if self.fault == fault::NO_FWD {
                    vec![]
                } else {
                    vec![Out { to: side.other(), txn: tx.clone() }]
                }
            }
            Txn::Rt { stx, .. } => {
                // Addressed RT Response: Index 0 is consumed, every other is forwarded
                if (stx >> 1) & 0xF == 0 && self.fault != fault::FWD_RESP0 {
                    vec![]
                } else {
                    vec![Out { to: side.other(), txn: tx.clone() }]
                }
            }
            _ => vec![Out { to: side.other(), txn: tx.clone() }],
        }
    }
}

/// Checks the behaviour of a Re-timer from the Transactions it receives and sends.
#[derive(Clone, Debug, Default)]
pub struct RetimerChecker {
    pub violations: Vec<(Rule, String)>,
    rf: Option<u8>,
    cf: Option<u8>,
}

impl RetimerChecker {
    fn flag(&mut self, r: Rule, msg: String) {
        self.violations.push((r, msg));
    }

    pub fn ids(&self) -> std::collections::BTreeSet<&'static str> {
        self.violations.iter().map(|v| v.0.id()).collect()
    }

    /// `on_board` as of the Re-timer under check.
    pub fn check(&mut self, on_board: bool, side: Side, tx: &Txn, outs: &[Out]) {
        match tx {
            Txn::Rt { stx, data } if stx & 0x20 != 0 => {
                let idx = (stx >> 1) & 0xF;
                match side {
                    Side::Router => self.rf = Some(idx + 1),
                    Side::Cable => self.cf = Some(idx + 1),
                }
                let ok = outs.len() == 1 && outs[0].to == side.other() && matches!(&outs[0].txn, Txn::Rt { stx: s2, data: d2 } if (s2 >> 1) & 0xF == (idx + 1) & 0xF && s2 & !0x1E == stx & !0x1E && d2 == data);
                if !ok {
                    self.flag(Rule::RetimerIndex, format!("Broadcast RT with Index {idx} at the {side:?} port: forwarded as {outs:?}"));
                }
            }
            Txn::Rt { stx, .. } if stx & 1 == 1 => {
                let idx = (stx >> 1) & 0xF;
                let own = if side == Side::Router { self.rf } else { self.cf };
                let mine = idx == 0 || own == Some(idx);
                let forwarded = outs.iter().any(|o| o.to == side.other());
                let answered = outs.iter().any(|o| o.to == side);
                let may_skip_answer = on_board && side == Side::Cable && idx != 0;
                if mine && (forwarded || (!answered && !may_skip_answer)) {
                    self.flag(Rule::RetimerAddressed, format!("Addressed RT Command with Index {idx} for this Re-timer: answered {answered}, forwarded {forwarded}"));
                } else if !mine && (answered || !forwarded || outs.iter().any(|o| o.txn != *tx)) {
                    self.flag(Rule::RetimerAddressed, format!("Addressed RT Command with foreign Index {idx}: must be forwarded unchanged without a response ({outs:?})"));
                }
            }
            Txn::Rt { stx, .. } => {
                let idx = (stx >> 1) & 0xF;
                let forwarded = outs.iter().any(|o| o.to == side.other() && o.txn == *tx);
                if (idx == 0 && !outs.is_empty()) || (idx != 0 && !forwarded) {
                    self.flag(Rule::RetimerAddressed, format!("Addressed RT Response with Index {idx}: {outs:?}"));
                }
            }
            _ => {}
        }
    }
}
