#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static int ty(vpiHandle h) { return h ? vpi_get(vpiType, h) : -99; }
static int fullis(vpiHandle h, const char *n) { const char *s = h ? vpi_get_str(vpiFullName, h) : NULL; return s && !strcmp(s, n); }
static vpiHandle rhs_of(const char *lhs) {
  vpiHandle it = vpi_iterate(vpiContAssign, vpi_handle_by_name("t", 0)), c, r = NULL;
  while (it && (c = vpi_scan(it))) { vpiHandle l = vpi_handle(vpiLhs, c); if (fullis(l, lhs)) r = vpi_handle(vpiRhs, c); }
  return r;
}
static vpiHandle operand(vpiHandle op, int k) { vpiHandle it = vpi_iterate(vpiOperand, op), c, r = NULL; int i = 0; while (it && (c = vpi_scan(it))) { if (i++ == k) r = c; } return r; }
static int nops(vpiHandle op) { vpiHandle it = vpi_iterate(vpiOperand, op); int n = 0; while (it && vpi_scan(it)) n++; return n; }
static int intval(vpiHandle h) { s_vpi_value v; v.format = vpiIntVal; vpi_get_value(h, &v); return v.value.integer; }
static PLI_INT32 probe(p_cb_data d) {
  vpiHandle y = rhs_of("t.y"), z = rhs_of("t.z"), k = rhs_of("t.k"), m = rhs_of("t.m"), p = rhs_of("t.p");
  vpiHandle n = rhs_of("t.n"), r = rhs_of("t.r"), bs = rhs_of("t.bs"), f = rhs_of("t.f");
  CHK("37.47.rhs-operation", ty(y) == vpiOperation && vpi_get(vpiOpType, y) == vpiAddOp);
  CHK("37.59.binary-two-operands", nops(y) == 2);
  CHK("37.59.operand-variable", fullis(operand(y, 0), "t.a") && fullis(operand(y, 1), "t.b"));
  CHK("37.59.unary-bitneg", ty(z) == vpiOperation && vpi_get(vpiOpType, z) == vpiBitNegOp && nops(z) == 1);
  CHK("37.59.reduction-and", ty(r) == vpiOperation && vpi_get(vpiOpType, r) == vpiUnaryAndOp);
  CHK("37.59.condition-op", ty(k) == vpiOperation && vpi_get(vpiOpType, k) == vpiConditionOp && nops(k) == 3);
  vpiHandle kc = operand(k, 0), kt = operand(k, 2);
  CHK("37.59.condition-operands", ty(kc) == vpiOperation && vpi_get(vpiOpType, kc) == vpiGtOp && ty(kt) == vpiConstant);
  CHK("37.59.constant-value", ty(n) == vpiConstant && vpi_get(vpiConstType, n) == vpiDecConst && intval(n) == 200 && vpi_get(vpiSize, n) == 8);
  CHK("37.59.concat-op", ty(m) == vpiOperation && vpi_get(vpiOpType, m) == vpiConcatOp && nops(m) == 2);
  vpiHandle m0 = operand(m, 0);
  CHK("37.59.part-select", ty(m0) == vpiPartSelect && fullis(vpi_handle(vpiParent, m0), "t.a"));
  CHK("37.59.part-select-ranges", m0 && intval(vpi_handle(vpiLeftRange, m0)) == 3 && intval(vpi_handle(vpiRightRange, m0)) == 0);
  CHK("37.59.part-select-top", ty(p) == vpiPartSelect && intval(vpi_handle(vpiLeftRange, p)) == 7 && intval(vpi_handle(vpiRightRange, p)) == 4);
  CHK("37.59.bit-select", ty(bs) == vpiBitSelect && fullis(vpi_handle(vpiParent, bs), "t.a"));
  CHK("37.59.bit-select-index", bs && intval(vpi_handle(vpiIndex, bs)) == 2);
  vpiHandle f0 = operand(f, 0);
  CHK("37.59.sys-func-call", ty(f0) == vpiSysFuncCall && !strcmp(vpi_get_str(vpiName, f0), "$clog2"));
  vpiHandle fa = f0 ? vpi_iterate(vpiArgument, f0) : NULL, a0 = fa ? vpi_scan(fa) : NULL;
  CHK("37.59.call-argument", fullis(a0, "t.b"));
  vpi_control(vpiFinish, 0);
  return 0;
}
static void reg(void) { s_cb_data cb = {0}; cb.reason = cbStartOfSimulation; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = { reg, 0 };
