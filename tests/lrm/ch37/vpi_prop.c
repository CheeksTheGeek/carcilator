#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int fullis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiFullName, h) : NULL; return s && !strcmp(s, n); }
static int op(vpiHandle h) { return ty(h) == vpiOperation ? vpi_get(vpiOpType, h) : -99; }
static vpiHandle operand(vpiHandle o, int k) { vpiHandle it = vpi_iterate(vpiOperand, o), c, r = NULL; int i = 0; while (it && (c = vpi_scan(it))) { if (i++ == k) r = c; } return r; }
static int nops(vpiHandle o) { vpiHandle it = vpi_iterate(vpiOperand, o); int n = 0; while (it && vpi_scan(it)) n++; return n; }
static int intval(vpiHandle h) { s_vpi_value v; v.format = vpiIntVal; vpi_get_value(h, &v); return v.value.integer; }
static vpiHandle spec(const char *n) { vpiHandle a = vpi_handle_by_name((char *)n, 0); return a ? vpi_handle(vpiProperty, a) : NULL; }
static vpiHandle pexpr(vpiHandle s) { return s ? vpi_handle(vpiPropertyExpr, s) : NULL; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle s1 = spec("t.p1"), e1 = pexpr(s1);
  CHK("37.50.property-is-spec", ty(s1) == vpiPropertySpec);
  vpiHandle ce = vpi_handle(vpiClockingEvent, s1);
  CHK("37.52.clocking-event", op(ce) == vpiPosedgeOp && nops(ce) == 1 && fullis(operand(ce, 0), "t.clk"));
  CHK("37.50.assertion-clocking-event", op(vpi_handle(vpiClockingEvent, vpi_handle_by_name("t.p1", 0))) == vpiPosedgeOp);
  CHK("37.52.disable-condition", fullis(vpi_handle(vpiDisableCondition, s1), "t.rst"));
  CHK("37.50.clock-not-inferred", vpi_get(vpiIsClockInferred, vpi_handle_by_name("t.p1", 0)) == 0);
  CHK("37.52.implication-op", op(e1) == vpiOverlapImplyOp && nops(e1) == 2);
  CHK("37.52.antecedent-expr", fullis(operand(e1, 0), "t.req"));
  vpiHandle dl = operand(e1, 1);
  CHK("37.54.unary-cycle-delay", op(dl) == vpiUnaryCycleDelayOp && nops(dl) == 3);
  CHK("37.54.delay-operands", fullis(operand(dl, 0), "t.ack") && intval(operand(dl, 1)) == 1 && intval(operand(dl, 2)) == 3);
  vpiHandle e2 = pexpr(spec("t.p2")), a2 = operand(e2, 0);
  CHK("37.52.nonoverlap-implication", op(e2) == vpiNonOverlapImplyOp && op(operand(e2, 1)) == vpiNotOp);
  CHK("37.54.cycle-delay", op(a2) == vpiCycleDelayOp && nops(a2) == 3 && fullis(operand(a2, 0), "t.req") && intval(operand(a2, 2)) == 1);
  vpiHandle rp = operand(a2, 1);
  CHK("37.54.consecutive-repeat", op(rp) == vpiConsecutiveRepeatOp && nops(rp) == 2 && fullis(operand(rp, 0), "t.ack") && intval(operand(rp, 1)) == 2);
  vpiHandle s3 = spec("t.p3");
  CHK("37.50.cover-property", ty(vpi_handle_by_name("t.p3", 0)) == vpiCover && ty(s3) == vpiPropertySpec);
  CHK("37.52.expr-operand", op(pexpr(s3)) == vpiEqOp);
  vpiHandle e4 = pexpr(spec("t.p4"));
  CHK("37.52.not-op", op(e4) == vpiNotOp && nops(e4) == 1 && op(operand(e4, 0)) == vpiCompAndOp && nops(operand(e4, 0)) == 2);
  vpiHandle e5 = pexpr(spec("t.p5"));
  CHK("37.52.if-else-op", op(e5) == vpiIfElseOp && nops(e5) == 3 && fullis(operand(e5, 0), "t.req"));
  vpiHandle e6 = pexpr(spec("t.p6"));
  CHK("37.52.eventually-strong", op(e6) == vpiEventuallyOp && vpi_get(vpiOpStrong, e6) == 1 && fullis(operand(e6, 0), "t.ack"));
  CHK("37.52.weak-op-not-strong", vpi_get(vpiOpStrong, e1) == 0 || vpi_get(vpiOpStrong, e1) == vpiUndefined);
  vpiHandle a1 = vpi_handle_by_name("t.p1", 0);
  CHK("37.49.end-location", vpi_get(vpiEndLine, a1) == vpi_get(vpiStartLine, a1) && vpi_get(vpiEndColumn, a1) > vpi_get(vpiColumn, a1));
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = { reg, 0 };
