// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Table.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! TABLE TRANSFORMATIONS:
//!   Look for combo always (or assign) blocks that are small enough, with few enough
//!   inputs, that the whole block can be replaced by lookups in constant-pool tables
//!   built by simulating the block for every input value (V3Simulate).
//!
//! The caller gates the pass on `!lintOnly && fTable` (Verilator.cpp:575).

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VAccess, VSigning, VVarType, Visitor};
use carc_util::FileLineId;

use crate::Ctx;
use crate::v3_shared_tmps::SharedTmps;
use crate::v3_simulate::SimulateVisitor;

// CONFIG
// 1MB is max table size (better be lots of instructs to be worth it!)
const TABLE_MAX_BYTES: f64 = 1024.0 * 1024.0;
// 64MB is close to max memory of some systems (256MB or so), so don't get out of control
const TABLE_TOTAL_BYTES: f64 = 64.0 * 1024.0 * 1024.0;
// Worth no more than 8 bytes of data to replace an instruction
const TABLE_SPACE_TIME_MULT: f64 = 8.0;
// If < 32 instructions, not worth the effort
const TABLE_MIN_NODE_COUNT: i32 = 32;
// Assume an instruction is 4 bytes
const TABLE_BYTES_PER_INST: i32 = 4;

fn vl_mask_i(bits: u32) -> u32 {
    if bits >= 32 {
        u32::MAX
    } else {
        (1u32 << bits) - 1
    }
}

/// `TableBuilder`: class for holding lookup table state during construction.
struct TableBuilder {
    fl: FileLineId,
    consp: Option<NodeId>,      // The lookup table initializer values
    var_scopep: Option<NodeId>, // The scoped variable holding the table
}

impl TableBuilder {
    fn new(fl: FileLineId) -> TableBuilder {
        TableBuilder {
            fl,
            consp: None,
            var_scopep: None,
        }
    }

    fn set_table_size(
        &mut self,
        ast: &mut Ast,
        dt: &mut DTypeTable,
        elem_dtypep: NodeId,
        size: u32,
    ) {
        assert!(self.consp.is_none(), "Table size already set");
        assert!(size > 0, "Size zero");
        // Create data type
        let width = ast.width(elem_dtypep);
        let sub_dtypep = if ast.is_string_dtype(elem_dtypep) || ast.is_double_dtype(elem_dtypep) {
            elem_dtypep
        } else {
            dt.find_bit(ast, self.fl, width, width, VSigning::UNSIGNED)
        };
        let rangep = ast.new_range_ints(dt, self.fl, size as i32, 0);
        let table_dtypep = dt.new_unpack_array_dtype(ast, self.fl, sub_dtypep, rangep);
        // Create table initializer (with default value 0)
        let defaultp = if ast.is_string_dtype(elem_dtypep) {
            ast.new_const_num(dt, self.fl, carc_ast::V3Number::from_str(""))
        } else if ast.is_double_dtype(elem_dtypep) {
            ast.new_const_num(dt, self.fl, carc_ast::V3Number::from_f64(0.0))
        } else {
            ast.new_const_widthed(dt, self.fl, width, 0)
        };
        self.consp = Some(ast.new_cons_array(self.fl, table_dtypep, Some(defaultp)));
    }

    fn add_value(
        &mut self,
        ast: &mut Ast,
        dt: &mut DTypeTable,
        index: u32,
        value: &carc_ast::V3Number,
    ) {
        assert!(self.var_scopep.is_none(), "Table variable already created");
        // Default value is zero/empty string so don't add it
        if value.is_string() {
            if value.to_string_bytes().is_empty() {
                return;
            }
        } else if value.is_eq_zero() {
            return;
        }
        let c = ast.new_const_num(dt, self.fl, value.clone());
        ast.cons_array_set_value(self.consp.expect("table size"), index as u64, c);
    }

    fn var_scopep(&mut self, ast: &mut Ast, netlist: NodeId, dt: &mut DTypeTable) -> NodeId {
        if self.var_scopep.is_none() {
            let consp = self.consp.expect("table size");
            let refp = crate::v3_const_pool::find(ast, netlist, dt, consp);
            self.var_scopep = ast.var_ref_data(refp).var_scopep;
            ast.delete_tree(refp);
        }
        self.var_scopep.unwrap()
    }
}

impl TableBuilder {
    /// `~TableBuilder`: delete the initializer (the constant pool holds a copy).
    fn finish(&mut self, ast: &mut Ast) {
        if let Some(c) = self.consp.take() {
            ast.delete_tree(c);
        }
    }
}

/// `TableOutputVar`: output variable state during table conversion of logic.
struct TableOutputVar {
    var_scopep: NodeId,      // The output variable
    ord: u32,                // Output ordinal number in this block
    may_be_unassigned: bool, // If true, then this variable may be unassigned through
    // some path through the block being table converted
    table_builder: TableBuilder,
}

impl TableOutputVar {
    fn new(ast: &Ast, var_scopep: NodeId, ord: u32) -> TableOutputVar {
        TableOutputVar {
            var_scopep,
            ord,
            may_be_unassigned: false,
            table_builder: TableBuilder::new(ast.fileline(var_scopep)),
        }
    }
}

// TableVisitor
struct TableVisitor<'a> {
    ctx: &'a mut Ctx,
    netlist: NodeId,
    dt: DTypeTable,
    // STATE
    total_bytes: f64,       // Total bytes in tables created
    stat_tables_cre: f64,   // Statistic tracking
    index_tmps: SharedTmps, // Table index variables

    //  State cleared on each scope
    scopep: Option<NodeId>, // Current SCOPE

    //  State cleared on each always/assignw
    assign_dly: bool, // Consists of delayed assignments instead of normal assignments
    in_width_bits: u32, // Input table width - in bits
    out_width_bytes: u32, // Output table width - in bytes
    in_varps: Vec<NodeId>, // Input variable list
    out_varps: Vec<TableOutputVar>, // Output variable list
}

impl TableVisitor<'_> {
    /// `simulateVarRefCb`: called on each unique varref encountered by the checking simulation.
    fn simulate_var_ref_cb(&mut self, ast: &Ast, nodep: NodeId) {
        let d = ast.var_ref_data(nodep);
        let (vscp, varp, access) = (
            d.var_scopep.expect("scoped"),
            d.varp.expect("linked"),
            d.access,
        );
        if access.is_write_or_rw() {
            // We'll make the table with a separate natural alignment for each output var, so
            // always have 8, 16 or 32 bit widths, so use widthTotalBytes
            let dt = ast.skip_refp(ast.dtype(varp).expect("var dtype"));
            self.out_width_bytes += ast.width_total_bytes(dt) as u32;
            let ord = self.out_varps.len() as u32;
            self.out_varps.push(TableOutputVar::new(ast, vscp, ord));
        }
        if access.is_read_or_rw() {
            self.in_width_bits += ast.width(varp) as u32;
            self.in_varps.push(vscp);
        }
    }

    fn tree_test(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Process alw/assign tree
        self.in_width_bits = 0;
        self.out_width_bytes = 0;
        self.in_varps.clear();
        self.out_varps.clear();

        // Collect stats
        let mut chkvis = SimulateVisitor::new(self.dt.typetable);
        chkvis.main_table_check(ast, nodep);
        for r in std::mem::take(&mut chkvis.var_ref_events) {
            self.simulate_var_ref_cb(ast, r);
        }
        self.assign_dly = chkvis.is_assign_dly();

        // Calc data storage in bytes
        let chg_width = self.out_varps.len();
        let space =
            2f64.powf(self.in_width_bits as f64) * (self.out_width_bytes as f64 + chg_width as f64);
        // Instruction count bytes (ok, it's space also not time :)
        let time // max(_, 1), so we won't divide by zero
            = f64::max(
                (chkvis.instr_count() * TABLE_BYTES_PER_INST + chkvis.data_count()) as f64,
                1.0,
            );
        if chkvis.is_impure() {
            chkvis.clear_optimizable(Some(nodep), "Table creates side effects");
        }
        if chkvis.is_coverage() {
            chkvis.clear_optimizable(Some(nodep), "Table removes coverage points");
        }
        if self.out_width_bytes == 0 || self.in_width_bits == 0 {
            chkvis.clear_optimizable(Some(nodep), "Table has no outputs");
        }
        if chkvis.instr_count() < TABLE_MIN_NODE_COUNT {
            chkvis.clear_optimizable(Some(nodep), "Table has too few nodes involved");
        }
        if space > TABLE_MAX_BYTES {
            chkvis.clear_optimizable(Some(nodep), "Table takes too much space");
        }
        if space > time * TABLE_SPACE_TIME_MULT {
            chkvis.clear_optimizable(Some(nodep), "Table has bad tradeoff");
        }
        if self.total_bytes > TABLE_TOTAL_BYTES {
            chkvis.clear_optimizable(Some(nodep), "Table out of memory");
        }
        if chkvis.optimizable() {
            self.total_bytes += space;
        }
        chkvis.optimizable()
    }

    fn replace_with_table(&mut self, ast: &mut Ast, nodep: NodeId) {
        // We've determined this table of nodes is optimizable, do it.
        self.stat_tables_cre += 1.0;

        let fl = ast.fileline(nodep);

        // We will need a table index variable, create it here.
        let scopep = self.scopep.expect("Always outside scope");
        let index_vscp =
            self.index_tmps
                .make_bits(ast, &mut self.dt, fl, scopep, self.in_width_bits as i32, "");

        // The 'output assigned' table builder
        let mut output_assigned = TableBuilder::new(fl);
        let n_out = self.out_varps.len() as i32;
        let n_out_dt = self.dt.find_bit(ast, fl, n_out, n_out, VSigning::UNSIGNED);
        output_assigned.set_table_size(ast, &mut self.dt, n_out_dt, vl_mask_i(self.in_width_bits));

        // Set sizes of output tables
        for i in 0..self.out_varps.len() {
            let vscp = self.out_varps[i].var_scopep;
            let dtypep = ast.dtype(vscp).expect("vscp dtype");
            self.out_varps[i].table_builder.set_table_size(
                ast,
                &mut self.dt,
                dtypep,
                vl_mask_i(self.in_width_bits),
            );
        }

        // Populate the tables
        self.create_tables(ast, nodep, &mut output_assigned);

        let stmtsp = self.create_lookup_input(ast, fl, index_vscp);
        let assigned_vscp = output_assigned.var_scopep(ast, self.netlist, &mut self.dt);
        self.create_output_assigns(ast, nodep, stmtsp, index_vscp, assigned_vscp);

        // Link it in.
        // Replace the body, keeping the AstAlways itself under its AstActive
        let old = ast.op(nodep, 2).expect("Always without statements");
        let old = ast.unlink_fr_back_with_next(old);
        ast.delete_tree(old);
        ast.add_op2p(nodep, stmtsp);

        output_assigned.finish(ast);
        for tov in &mut self.out_varps {
            tov.table_builder.finish(ast);
        }
    }

    fn create_tables(&mut self, ast: &mut Ast, nodep: NodeId, output_assigned: &mut TableBuilder) {
        // Create table
        // There may be a simulation path by which the output doesn't change value.
        // We could bail on these cases, or we can have a "change it" boolean.
        // We've chosen the latter route, since recirc is common in large FSMs.
        let mut simvis = SimulateVisitor::new(self.dt.typetable);
        for i in 0..=vl_mask_i(self.in_width_bits) {
            let in_value = i;
            // Make a new simulation structure so we can set new input values
            // Above simulateVisitor clears user 3, so
            // all outputs default to nullptr to mean 'recirculating'.
            simvis.clear();

            // Set all inputs to the constant
            let mut shift = 0u32;
            for &invscp in &self.in_varps {
                // LSB is first variable, so extract it that way
                let w = ast.width(invscp);
                let v = vl_mask_i(w as u32) & in_value.checked_shr(shift).unwrap_or(0);
                let cnst = carc_ast::V3Number::with_value(w, v, true);
                simvis.new_value(ast, invscp, &cnst);
                shift += w as u32;
                // We are using 32 bit arithmetic, because there's no way the input table can be
                // 2^32 bytes!
                assert!(shift <= 32, "shift overflow");
            }

            // Simulate
            simvis.main_table_emulate(ast, nodep);
            assert!(
                simvis.optimizable(),
                "Optimizable cleared, even though earlier test run said not: {}",
                simvis.why_not_message()
            );

            // Build output value tables and the assigned flags table
            let mut output_assigned_mask =
                carc_ast::V3Number::with_value(self.out_varps.len() as i32, 0, true);
            for tov in &mut self.out_varps {
                if let Some(outnump) = simvis.fetch_out_number_null(tov.var_scopep) {
                    assert!(!outnump.is_any_xz(), "Table should not contain X/Z");
                    output_assigned_mask.set_bit(tov.ord as i32, 1); // Mark output as assigned
                    tov.table_builder
                        .add_value(ast, &mut self.dt, in_value, outnump);
                } else {
                    tov.may_be_unassigned = true;
                }
            }

            // Set changed table
            output_assigned.add_value(ast, &mut self.dt, in_value, &output_assigned_mask);
        } // each value
    }

    fn create_lookup_input(&mut self, ast: &mut Ast, fl: FileLineId, index_vscp: NodeId) -> NodeId {
        // Concat inputs into a single temp variable (inside always)
        // First var in inVars becomes the LSB of the concat
        let mut concatp: Option<NodeId> = None;
        for &invscp in &self.in_varps.clone() {
            let refp = ast.new_var_ref_vscp(fl, invscp, VAccess::READ);
            concatp = Some(match concatp {
                Some(c) => ast.new_concat(&mut self.dt, fl, refp, c),
                None => refp,
            });
        }
        let lhs = ast.new_var_ref_vscp(fl, index_vscp, VAccess::WRITE);
        ast.new_node_assign(NodeKind::Assign, fl, lhs, concatp.expect("no inputs"))
    }

    fn select(&mut self, ast: &mut Ast, fl: FileLineId, fromp: NodeId, indexp: NodeId) -> NodeId {
        let from_ref = ast.new_var_ref_vscp(fl, fromp, VAccess::READ);
        let index_ref = ast.new_var_ref_vscp(fl, indexp, VAccess::READ);
        ast.new_array_sel(fl, from_ref, index_ref)
    }

    fn create_output_assigns(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        stmtsp: NodeId,
        index_vscp: NodeId,
        output_assigned_table_vscp: NodeId,
    ) {
        let fl = ast.fileline(nodep);
        let n_out = self.out_varps.len() as i32;
        for i in 0..self.out_varps.len() {
            let (vscp, ord, mbu) = {
                let t = &self.out_varps[i];
                (t.var_scopep, t.ord, t.may_be_unassigned)
            };
            let tab_vscp =
                self.out_varps[i]
                    .table_builder
                    .var_scopep(ast, self.netlist, &mut self.dt);
            let alhsp = ast.new_var_ref_vscp(fl, vscp, VAccess::WRITE);
            let arhsp = self.select(ast, fl, tab_vscp, index_vscp);
            let kind = if self.assign_dly {
                NodeKind::AssignDly
            } else {
                NodeKind::Assign
            };
            let mut outsetp = ast.new_node_assign(kind, fl, alhsp, arhsp);

            // If this output is unassigned on some code paths, wrap the assignment in an If
            if mbu {
                let mut chg = carc_ast::V3Number::with_value(n_out, 0, true);
                chg.set_bit(ord as i32, 1);
                let sel = self.select(ast, fl, output_assigned_table_vscp, index_vscp);
                let cm = ast.new_const_num(&mut self.dt, fl, chg);
                let andp = ast.new_biop_from_lhs(NodeKind::And, fl, sel, cm);
                let zero = ast.new_const_widthed(&mut self.dt, fl, n_out, 0);
                let condp = ast.new_neq(&mut self.dt, fl, andp, zero);
                outsetp = ast.new_if(fl, condp, Some(outsetp), None);
            }

            ast.add_next(Some(stmtsp), outsetp);
        }
    }
}

impl Visitor for TableVisitor<'_> {
    // VISITORS
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.scopep;
        self.scopep = Some(nodep);
        ast.iterate_children(self, nodep);
        self.scopep = saved;
    }
    fn visit_always(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.tree_test(ast, nodep) {
            // Well, then, I'll be a memory hog.
            self.replace_with_table(ast, nodep);
        }
    }
    fn visit_node_assign(&mut self, _ast: &mut Ast, _nodep: NodeId) {
        // It's nearly impossible to have a large enough assign to make this worthwhile
        // For now we won't bother.
        // Accelerated: no iterate
    }
}

/// `V3Table::tableAll`
pub fn table_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let tt = ast
        .netlist_data(netlist)
        .type_tablep
        .expect("Netlist without TypeTable");
    let mut v = TableVisitor {
        ctx,
        netlist,
        dt: DTypeTable::new(tt),
        total_bytes: 0.0,
        stat_tables_cre: 0.0,
        index_tmps: SharedTmps::new("__Vtableidx", VVarType::BLOCKTEMP),
        scopep: None,
        assign_dly: false,
        in_width_bits: 0,
        out_width_bytes: 0,
        in_varps: Vec::new(),
        out_varps: Vec::new(),
    };
    ast.accept(&mut v, netlist);
    v.ctx
        .diag
        .stats
        .add("Optimizations, Tables created", v.stat_tables_cre);
    ast.do_deletes();
}
