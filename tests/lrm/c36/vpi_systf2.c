#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static PLI_INT32 inc_comp(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  vpi_put_userdata(call, (void *)0x1234);
  CHK("38.37.call-type-is-sysfunccall", vpi_get(vpiType, call) == vpiSysFuncCall);
  CHK("38.37.call-name", strcmp(vpi_get_str(vpiName, call), "$pli_inc") == 0);
  vpiHandle it = vpi_iterate(vpiArgument, call);
  vpiHandle a = vpi_scan(it);
  CHK("37.sysfunc-argument-is-the-variable-type", vpi_get(vpiType, a) == vpiReg || vpi_get(vpiType, a) == vpiIntVar);
  CHK("37.sysfunc-argument-size", vpi_get(vpiSize, a) == 32);
  CHK("37.sysfunc-argument-name", strcmp(vpi_get_str(vpiName, a), "x") == 0);
  CHK("38.37.one-argument-only", vpi_scan(it) == NULL);
  return 0;
}
static PLI_INT32 inc_call(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  static int once;
  if (!once++) CHK("38.37.userdata-kept-from-compiletf", vpi_get_userdata(call) == (void *)0x1234);
  vpiHandle it = vpi_iterate(vpiArgument, call);
  vpiHandle a = vpi_scan(it);
  s_vpi_value v; v.format = vpiIntVal;
  vpi_get_value(a, &v);
  int old = v.value.integer;
  v.value.integer = old + 1;
  vpi_put_value(a, &v, NULL, vpiNoDelay);
  s_vpi_value r; r.format = vpiIntVal; r.value.integer = old;
  vpi_put_value(call, &r, NULL, vpiNoDelay);
  vpi_free_object(it);
  return 0;
}
static PLI_INT32 isx_call(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  vpiHandle it = vpi_iterate(vpiArgument, call);
  vpiHandle a = vpi_scan(it);
  s_vpi_value v; v.format = vpiVectorVal;
  vpi_get_value(a, &v);
  int unk = v.value.vector[0].bval & 0xf;
  s_vpi_value r; r.format = vpiIntVal; r.value.integer = unk != 0;
  vpi_put_value(call, &r, NULL, vpiNoDelay);
  vpi_free_object(it);
  return 0;
}
static PLI_INT32 hex_call(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  vpiHandle it = vpi_iterate(vpiArgument, call);
  vpiHandle a = vpi_scan(it);
  s_vpi_value v; v.format = vpiHexStrVal;
  vpi_get_value(a, &v);
  CHK("38.15.wide-argument-hex", strcmp(v.value.str, "3f0f0f0f0f0f0f0f0f") == 0);
  CHK("37.wide-argument-size", vpi_get(vpiSize, a) == 70);
  vpi_free_object(it);
  return 0;
}
static PLI_INT32 noargs_comp(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  CHK("38.37.no-arguments-iterate-null", vpi_iterate(vpiArgument, call) == NULL);
  return 0;
}
static PLI_INT32 noargs_call(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  s_vpi_value r; r.format = vpiIntVal; r.value.integer = 7;
  vpi_put_value(call, &r, NULL, vpiNoDelay);
  return 0;
}
static PLI_INT32 str_call(PLI_BYTE8 *u) {
  vpiHandle call = vpi_handle(vpiSysTfCall, 0);
  vpiHandle it = vpi_iterate(vpiArgument, call);
  vpiHandle a = vpi_scan(it);
  s_vpi_value v; v.format = vpiStringVal;
  vpi_get_value(a, &v);
  CHK("38.15.string-literal-argument", strcmp(v.value.str, "hey") == 0);
  vpiHandle b = vpi_scan(it);
  s_vpi_value d; d.format = vpiRealVal;
  vpi_get_value(b, &d);
  CHK("38.15.real-argument", d.value.real == 1.5);
  vpi_free_object(it);
  return 0;
}
static void reg_sys(void) {
  s_vpi_systf_data t;
  memset(&t, 0, sizeof t);
  t.type = vpiSysFunc; t.sysfunctype = vpiIntFunc; t.tfname = "$pli_inc"; t.calltf = inc_call; t.compiletf = inc_comp;
  vpi_register_systf(&t);
  t.tfname = "$pli_isx"; t.calltf = isx_call; t.compiletf = 0;
  vpi_register_systf(&t);
  t.tfname = "$pli_noargs"; t.calltf = noargs_call; t.compiletf = noargs_comp;
  vpi_register_systf(&t);
  memset(&t, 0, sizeof t);
  t.type = vpiSysTask; t.tfname = "$pli_hex"; t.calltf = hex_call;
  vpiHandle h = vpi_register_systf(&t);
  t.tfname = "$pli_str"; t.calltf = str_call;
  vpi_register_systf(&t);
  s_vpi_systf_data q;
  vpi_get_systf_info(h, &q);
  CHK("38.37.get-systf-info", q.type == vpiSysTask && strcmp(q.tfname, "$pli_hex") == 0 && q.calltf == hex_call);
}
void (*vlog_startup_routines[])(void) = { reg_sys, 0 };
