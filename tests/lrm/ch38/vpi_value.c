#include "vpi_user.h"
#include "sv_vpi_user.h"
#include <string.h>
#include <stdio.h>
#define CHK(id, c) vpi_printf("%s %s\n", (c) ? "PASS" : "FAIL", id)
static vpiHandle H(const char *n) { return vpi_handle_by_name((char *)n, 0); }
static const char *bin(const char *n) { s_vpi_value v; v.format = vpiBinStrVal; vpi_get_value(H(n), &v); return v.value.str; }
static const char *hex(const char *n) { s_vpi_value v; v.format = vpiHexStrVal; vpi_get_value(H(n), &v); return v.value.str; }
static const char *oct(const char *n) { s_vpi_value v; v.format = vpiOctStrVal; vpi_get_value(H(n), &v); return v.value.str; }
static int scl(const char *n) { s_vpi_value v; v.format = vpiScalarVal; vpi_get_value(H(n), &v); return v.value.scalar; }
static void putfmt(const char *n, int fmt, const char *s) { s_vpi_value v; v.format = fmt; v.value.str = (char *)s; vpi_put_value(H(n), &v, NULL, vpiNoDelay); }
static PLI_INT32 probe2(p_cb_data d) {
  s_vpi_value g; g.format = vpiIntVal; vpi_get_value(H("t.d8"), &g);
  CHK("38.34.put-inertial-delay", g.value.integer == 0x33);
  return 0;
}
static PLI_INT32 probe(p_cb_data d) {
  s_vpi_value v;
  CHK("38.15.binstr-xz", strcmp(bin("t.xv"), "x1z0") == 0);
  CHK("38.15.hexstr-all-x", strcmp(hex("t.allx"), "xxx") == 0);
  CHK("38.15.hexstr-some-x-all-z", strcmp(hex("t.hx1"), "Xz") == 0);
  CHK("38.15.hexstr-some-z-all-x", strcmp(hex("t.hx2"), "Zx") == 0);
  CHK("38.15.octstr-xz", strcmp(oct("t.oc"), "Xz2") == 0);
  v.format = vpiVectorVal; vpi_get_value(H("t.xv"), &v);
  CHK("38.15.vector-aval-bval", (v.value.vector[0].aval & 0xf) == 0xC && (v.value.vector[0].bval & 0xf) == 0xA);
  v.format = vpiVectorVal; vpi_get_value(H("t.w70"), &v);
  CHK("38.15.vector-multiword", v.value.vector[0].aval == 0xCCCCDDDDu && v.value.vector[1].aval == 0xAAAABBBBu && (v.value.vector[2].aval & 0x3f) == 0x3 && v.value.vector[0].bval == 0);
  v.format = vpiIntVal; vpi_get_value(H("t.xv"), &v);
  CHK("38.15.intval-xz-to-zero", v.value.integer == 4);
  v.format = vpiIntVal; vpi_get_value(H("t.i32"), &v);
  CHK("38.15.intval-signed", v.value.integer == -5);
  CHK("38.15.scalarval-z-x-1", scl("t.s1") == vpiZ && scl("t.s2") == vpiX && scl("t.s3") == vpi1);
  v.format = vpiRealVal; vpi_get_value(H("t.rl"), &v);
  CHK("38.15.realval", v.value.real == -2.5);
  v.format = vpiStringVal; vpi_get_value(H("t.txt"), &v);
  CHK("38.15.stringval-vector", strcmp(v.value.str, "AB") == 0);
  v.format = vpiStringVal; vpi_get_value(H("t.str"), &v);
  CHK("38.15.stringval-string-var", strcmp(v.value.str, "hello") == 0);
  v.format = vpiObjTypeVal; vpi_get_value(H("t.v8"), &v);
  CHK("38.15.objtype-vector", v.format == vpiVectorVal && (v.value.vector[0].aval & 0xff) == 0xA5);
  v.format = vpiObjTypeVal; vpi_get_value(H("t.i32"), &v);
  CHK("38.15.objtype-int", v.format == vpiIntVal && v.value.integer == -5);
  v.format = vpiObjTypeVal; vpi_get_value(H("t.rl"), &v);
  CHK("38.15.objtype-real", v.format == vpiRealVal && v.value.real == -2.5);
  v.format = vpiObjTypeVal; vpi_get_value(H("t.s3"), &v);
  CHK("38.15.objtype-scalar", v.format == vpiScalarVal && v.value.scalar == vpi1);
  v.format = vpiTimeVal; vpi_get_value(H("t.tm"), &v);
  CHK("38.15.timeval", v.value.time && v.value.time->high == 1 && v.value.time->low == 2);
  /* puts */
  putfmt("t.d1", vpiBinStrVal, "10x1z000");
  CHK("38.34.put-binstr-xz", strcmp(bin("t.d1"), "10x1z000") == 0);
  putfmt("t.d2", vpiHexStrVal, "xz");
  CHK("38.34.put-hexstr-xz", strcmp(bin("t.d2"), "xxxxzzzz") == 0);
  putfmt("t.d3", vpiOctStrVal, "7x");
  CHK("38.34.put-octstr-x", strcmp(bin("t.d3"), "00111xxx") == 0);
  s_vpi_vecval vec[3]; memset(vec, 0, sizeof vec); vec[0].aval = 0xC; vec[0].bval = 0xA; /* x1z0 in the low nibble */
  v.format = vpiVectorVal; v.value.vector = vec; vpi_put_value(H("t.d4"), &v, NULL, vpiNoDelay);
  CHK("38.34.put-vector-xz", strcmp(bin("t.d4"), "0000x1z0") == 0);
  v.format = vpiScalarVal; v.value.scalar = vpiX; vpi_put_value(H("t.d7"), &v, NULL, vpiNoDelay);
  CHK("38.34.put-scalar-x", scl("t.d7") == vpiX);
  v.format = vpiScalarVal; v.value.scalar = vpiZ; vpi_put_value(H("t.d7"), &v, NULL, vpiNoDelay);
  CHK("38.34.put-scalar-z", scl("t.d7") == vpiZ);
  v.format = vpiIntVal; v.value.integer = -1; vpi_put_value(H("t.d5"), &v, NULL, vpiNoDelay);
  CHK("38.34.put-intval-truncates", strcmp(bin("t.d5"), "11111111") == 0);
  memset(vec, 0, sizeof vec); vec[0].aval = 0xdeadbeefu; vec[1].aval = 0x12345678u; vec[2].aval = 0x15; vec[2].bval = 0x0;
  v.format = vpiVectorVal; v.value.vector = vec; vpi_put_value(H("t.d6"), &v, NULL, vpiNoDelay);
  s_vpi_value g; g.format = vpiVectorVal; vpi_get_value(H("t.d6"), &g);
  CHK("38.34.put-vector-multiword", g.value.vector[0].aval == 0xdeadbeefu && g.value.vector[1].aval == 0x12345678u && (g.value.vector[2].aval & 0x3f) == 0x15);
  v.format = vpiRealVal; v.value.real = 3.25; vpi_put_value(H("t.dr"), &v, NULL, vpiNoDelay);
  g.format = vpiRealVal; vpi_get_value(H("t.dr"), &g);
  CHK("38.34.put-realval", g.value.real == 3.25);
  v.format = vpiIntVal; v.value.integer = 42; vpi_put_value(H("t.di"), &v, NULL, vpiNoDelay);
  g.format = vpiIntVal; vpi_get_value(H("t.di"), &g);
  CHK("38.34.put-intval-int-var", g.value.integer == 42);
  v.format = vpiStringVal; v.value.str = (char *)"world!"; vpi_put_value(H("t.ds"), &v, NULL, vpiNoDelay);
  g.format = vpiStringVal; vpi_get_value(H("t.ds"), &g);
  CHK("38.34.put-stringval-string-var", strcmp(g.value.str, "world!") == 0);
  /* inertial delay and force/release flags */
  v.format = vpiIntVal; v.value.integer = 0x33; s_vpi_time tt; tt.type = vpiSimTime; tt.high = 0; tt.low = 0;
  vpi_put_value(H("t.d8"), &v, &tt, vpiInertialDelay);
  v.format = vpiIntVal; v.value.integer = 0x77; vpi_put_value(H("t.d9"), &v, NULL, vpiForceFlag);
  g.format = vpiIntVal; vpi_get_value(H("t.d9"), &g);
  CHK("38.34.force-flag", g.value.integer == 0x77);
  vpi_put_value(H("t.d9"), &v, NULL, vpiReleaseFlag);
  v.format = vpiIntVal; v.value.integer = 0x11; vpi_put_value(H("t.d9"), &v, NULL, vpiNoDelay);
  g.format = vpiIntVal; vpi_get_value(H("t.d9"), &g);
  CHK("38.34.release-flag-then-put", g.value.integer == 0x11);
  CHK("38.2.chk-error-clean", vpi_chk_error(NULL) == 0);
  { s_cb_data cb; memset(&cb, 0, sizeof cb); cb.reason = cbAfterDelay; s_vpi_time t; t.type = vpiSimTime; t.high = 0; t.low = 2; cb.time = &t; cb.cb_rtn = probe2; vpi_register_cb(&cb); }
  return 0;
}
static void reg(void) { s_cb_data cb; memset(&cb, 0, sizeof cb); cb.reason = cbAfterDelay; s_vpi_time t; t.type = vpiSimTime; t.high = 0; t.low = 3; cb.time = &t; cb.cb_rtn = probe; vpi_register_cb(&cb); }
void (*vlog_startup_routines[])(void) = {reg, 0};
