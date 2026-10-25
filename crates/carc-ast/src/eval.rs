//! `VEval` (V3AstAttr.h:1700-1800) and `AstNetlist::evalFuncp` (V3AstNodes.cpp:2367).

use crate::{Ast, NodeId, NodeKind};
use carc_util::FileLineId;

/// V3AstAttr.h:1716 `VEval`: the model's evaluation entry points, in creation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(clippy::upper_case_acronyms)]
pub enum VEval {
    STATIC,
    INITIAL,
    STL,
    SAMPLE,
    ICO,
    ACT,
    INACT,
    NBA,
    OBS,
    REACT,
    POSTPONED,
    FINAL,
}

impl VEval {
    /// `VEval::_ENUM_END`
    pub const ENUM_END: usize = 12;
    /// All values, in `FOR_EACH_EVAL` order.
    pub const ALL: [VEval; 12] = [
        VEval::STATIC,
        VEval::INITIAL,
        VEval::STL,
        VEval::SAMPLE,
        VEval::ICO,
        VEval::ACT,
        VEval::INACT,
        VEval::NBA,
        VEval::OBS,
        VEval::REACT,
        VEval::POSTPONED,
        VEval::FINAL,
    ];

    /// `VEval::ascii`
    pub fn ascii(self) -> &'static str {
        match self {
            VEval::STATIC => "STATIC",
            VEval::INITIAL => "INITIAL",
            VEval::STL => "STL",
            VEval::SAMPLE => "SAMPLE",
            VEval::ICO => "ICO",
            VEval::ACT => "ACT",
            VEval::INACT => "INACT",
            VEval::NBA => "NBA",
            VEval::OBS => "OBS",
            VEval::REACT => "REACT",
            VEval::POSTPONED => "POSTPONED",
            VEval::FINAL => "FINAL",
        }
    }
    /// `VEval::isIterated`
    pub fn is_iterated(self) -> bool {
        matches!(
            self,
            VEval::STL
                | VEval::ICO
                | VEval::ACT
                | VEval::INACT
                | VEval::NBA
                | VEval::OBS
                | VEval::REACT
        )
    }
    /// `VEval::hasTriggers`
    pub fn has_triggers(self) -> bool {
        matches!(
            self,
            VEval::STL | VEval::ICO | VEval::ACT | VEval::NBA | VEval::OBS | VEval::REACT
        )
    }
    /// `VEval::firstIteration`
    pub fn first_iteration(self) -> bool {
        matches!(self, VEval::STL | VEval::ICO)
    }
    /// `VEval::slow`
    pub fn slow(self) -> bool {
        matches!(
            self,
            VEval::STATIC | VEval::INITIAL | VEval::STL | VEval::FINAL
        )
    }
    /// `VEval::tag`
    pub fn tag(self) -> String {
        self.ascii().to_ascii_lowercase()
    }
    /// `VEval::funcName`
    pub fn func_name(self) -> String {
        format!("_eval_{}", self.tag())
    }
    /// `VEval::dumpTriggersFuncName`
    pub fn dump_triggers_func_name(self) -> String {
        format!("_eval_dump_triggers__{}", self.tag())
    }
}

impl Ast {
    /// `new AstCFunc{fl, name, scopep, rtnType}` (V3AstNodeOther.h:588); `cost` is
    /// `v3Global.opt.instrCountDpi()`.
    pub fn new_cfunc(
        &mut self,
        fl: FileLineId,
        name: &str,
        scopep: Option<NodeId>,
        rtn_type: &str,
        cost: i32,
    ) -> NodeId {
        let id = self.new_node(NodeKind::CFunc, fl);
        let d = self.c_func_data_mut(id);
        d.is_const = crate::VBoolOrUnknown::UNKNOWN;
        d.scopep = scopep;
        d.name = name.to_string();
        d.rtn_type = rtn_type.to_string();
        d.is_method = true;
        d.cost = cost;
        id
    }

    /// `AstNetlist::topScopep()`: a cached pointer set by V3Scope; trees loaded from a dump
    /// do not carry it, so look the singleton up under the modules.
    pub fn netlist_top_scopep(&self, netlist: NodeId) -> NodeId {
        if let Some(t) = self.netlist_data(netlist).top_scopep {
            return t;
        }
        let mut m = self.op1p(netlist);
        while let Some(modp) = m {
            let mut s = self.op1p(modp);
            while let Some(stmt) = s {
                if self.kind(stmt) == NodeKind::TopScope {
                    return stmt;
                }
                s = self.next(stmt);
            }
            m = self.next(modp);
        }
        panic!("Netlist without TopScope");
    }

    /// `AstNetlist::evalFuncp` (V3AstNodes.cpp:2367): lazily creates every entry point
    /// (and the trigger dump functions) at once, in order.
    pub fn netlist_eval_funcp(&mut self, netlist: NodeId, eval: VEval, cost: i32) -> NodeId {
        if let Some(Some(p)) = self.netlist_data(netlist).eval_funcps.get(eval as usize) {
            return *p;
        }
        let fl = self.fileline(netlist);
        let top = self.netlist_top_scopep(netlist);
        let scope_top = self.op2p(top).expect("TopScope without Scope");
        let mut evals = vec![None; VEval::ENUM_END];
        let mut dumps = vec![None; VEval::ENUM_END];
        for ieval in VEval::ALL {
            let funcp = self.new_eval_cfunc(fl, scope_top, &ieval.func_name(), ieval.slow(), cost);
            evals[ieval as usize] = Some(funcp);
            // Only the iterated functions report whether they did any work
            if ieval.is_iterated() {
                self.c_func_data_mut(funcp).rtn_type = "bool".to_string();
            }
            // Only a region with a trigger vector has anything to dump
            if ieval.has_triggers() {
                dumps[ieval as usize] = Some(self.new_eval_cfunc(
                    fl,
                    scope_top,
                    &ieval.dump_triggers_func_name(),
                    true,
                    cost,
                ));
            }
        }
        let d = self.netlist_data_mut(netlist);
        d.eval_funcps = evals;
        d.dump_triggers_funcps = dumps;
        self.netlist_data(netlist).eval_funcps[eval as usize].expect("eval func")
    }

    /// `AstNetlist::dumpTriggersFuncp`
    pub fn netlist_dump_triggers_funcp(
        &mut self,
        netlist: NodeId,
        eval: VEval,
        cost: i32,
    ) -> Option<NodeId> {
        self.netlist_eval_funcp(netlist, eval, cost);
        self.netlist_data(netlist).dump_triggers_funcps[eval as usize]
    }

    /// `newEvalFunc` lambda of `AstNetlist::evalFuncp`.
    fn new_eval_cfunc(
        &mut self,
        fl: FileLineId,
        scope_top: NodeId,
        name: &str,
        slow: bool,
        cost: i32,
    ) -> NodeId {
        let funcp = self.new_cfunc(fl, name, Some(scope_top), "", cost);
        let d = self.c_func_data_mut(funcp);
        d.dont_combine = true;
        d.is_static = false;
        d.is_loose = true;
        d.slow = slow;
        d.is_const = crate::VBoolOrUnknown::FALSE;
        d.decl_private = true;
        d.entry_point = true;
        d.keep_if_empty = true;
        self.add_op2p(scope_top, funcp); // addBlocksp
        funcp
    }
}
