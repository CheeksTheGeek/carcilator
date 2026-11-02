// The C++ twin of test_regress_rs/t/rsvpi_values.rs: the same VPI calls through vpi_user.h and
// VerilatedVpi, built with the reference Verilator to produce expected.txt.
//   verilator --cc --exe --vpi --public-flat-rw --no-l2name t_rsvpi_values.v t_rsvpi_values.cpp
#include "verilated.h"
#include "verilated_vpi.h"

#include VM_PREFIX_INCLUDE

#include "vpi_user.h"

#include <cstdio>
#include <cstring>
#include <string>

static vpiHandle H(const std::string& n) {
    return vpi_handle_by_name(const_cast<PLI_BYTE8*>(n.c_str()), nullptr);
}

static std::string get(vpiHandle h, int fmt) {
    s_vpi_value v;
    v.format = fmt;
    vpi_get_value(h, &v);
    char buf[256];
    switch (fmt) {
    case vpiBinStrVal:
    case vpiOctStrVal:
    case vpiHexStrVal:
    case vpiDecStrVal:
    case vpiStringVal: return std::string("'") + v.value.str + "'";
    case vpiIntVal: snprintf(buf, sizeof buf, "%d", v.value.integer); return buf;
    case vpiRealVal: snprintf(buf, sizeof buf, "%g", v.value.real); return buf;
    case vpiScalarVal: snprintf(buf, sizeof buf, "%d", v.value.scalar); return buf;
    case vpiVectorVal: {
        const int n = (vpi_get(vpiSize, h) + 31) / 32;
        std::string s;
        for (int i = 0; i < n; ++i) {
            snprintf(buf, sizeof buf, "%s%08x/%x", i ? " " : "", v.value.vector[i].aval,
                     v.value.vector[i].bval);
            s += buf;
        }
        return s;
    }
    default: return "?";
    }
}

static void put(vpiHandle h, int fmt, int ival, const char* sval, int flags = vpiNoDelay) {
    s_vpi_value v;
    v.format = fmt;
    v.value.integer = ival;
    if (sval) v.value.str = const_cast<PLI_BYTE8*>(sval);
    vpi_put_value(h, &v, nullptr, flags);
}

static const char* scopes(vpiHandle it, std::string* out, const std::string& ind) {
    while (vpiHandle s = vpi_scan(it)) {
        *out += ind + vpi_get_str(vpiFullName, s) + " (" + vpi_get_str(vpiDefName, s) + ")\n";
        if (vpiHandle sub = vpi_iterate(vpiModule, s)) scopes(sub, out, ind + "  ");
        vpi_release_handle(s);
    }
    return "";
}

static unsigned changes = 0;
static PLI_INT32 value_cb(p_cb_data cb) {
    s_vpi_time t;
    t.type = vpiSimTime;
    vpi_get_time(nullptr, &t);
    printf("cb cnt=%s at %u\n", get(H("t.cnt"), vpiHexStrVal).c_str(), t.low);
    ++changes;
    return 0;
}
static PLI_INT32 timed_cb(p_cb_data) {
    s_vpi_time t;
    t.type = vpiSimTime;
    vpi_get_time(nullptr, &t);
    printf("timed cb at %u\n", t.low);
    return 0;
}

int main(int argc, char** argv) {
    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};
    contextp->commandArgs(argc, argv);
    const std::unique_ptr<VM_PREFIX> topp{new VM_PREFIX{contextp.get(), ""}};
    topp->eval();

    // scopes
    std::string out;
    if (vpiHandle it = vpi_iterate(vpiModule, nullptr)) scopes(it, &out, "");
    printf("scopes:\n%s", out.c_str());

    // variables of t, parameters, sizes and types
    vpiHandle t = H("t");
    for (vpiHandle it = vpi_iterate(vpiReg, t); vpiHandle v = vpi_scan(it);) {
        printf("var %s size=%d type=%s signed=%d scalar=%d\n", vpi_get_str(vpiName, v),
               vpi_get(vpiSize, v), vpi_get_str(vpiType, v), vpi_get(vpiSigned, v),
               vpi_get(vpiScalar, v));
        vpi_release_handle(v);
    }
    for (vpiHandle it = vpi_iterate(vpiParameter, t); vpiHandle v = vpi_scan(it);) {
        printf("param %s = %s type=%s\n", vpi_get_str(vpiName, v), get(v, vpiIntVal).c_str(),
               vpi_get_str(vpiType, v));
        vpi_release_handle(v);
    }

    // every readable format
    vpiHandle r8 = H("t.r8"), s16 = H("t.s16"), wide = H("t.wide"), b1 = H("t.b1"),
              rl = H("t.rl");
    for (int f : {vpiBinStrVal, vpiOctStrVal, vpiHexStrVal, vpiDecStrVal, vpiIntVal,
                  vpiScalarVal, vpiVectorVal}) {
        printf("r8 fmt%d %s\n", f, get(r8, f).c_str());
    }
    put(r8, vpiStringVal, 0, "Z");
    printf("r8 string put/get %s\n", get(r8, vpiStringVal).c_str());
    put(r8, vpiHexStrVal, 0, "a5");
    printf("s16 int %s hex %s dec %s\n", get(s16, vpiIntVal).c_str(),
           get(s16, vpiHexStrVal).c_str(), get(s16, vpiDecStrVal).c_str());
    printf("wide hex %s bin-len %zu vec %s\n", get(wide, vpiHexStrVal).c_str(),
           get(wide, vpiBinStrVal).size(), get(wide, vpiVectorVal).c_str());
    printf("b1 scalar %s int %s\n", get(b1, vpiScalarVal).c_str(), get(b1, vpiIntVal).c_str());
    printf("rl real %s\n", get(rl, vpiRealVal).c_str());

    // ranges, indices, part selects
    for (const char* n : {"t.wide", "t.mem", "t.r8"}) {
        vpiHandle v = H(n);
        printf("ranges %s:", n);
        for (vpiHandle it = vpi_iterate(vpiRange, v); vpiHandle r = vpi_scan(it);) {
            vpiHandle l = vpi_handle(vpiLeftRange, r), rr = vpi_handle(vpiRightRange, r);
            printf(" [%s:%s]", get(l, vpiIntVal).c_str(), get(rr, vpiIntVal).c_str());
            vpi_release_handle(l);
            vpi_release_handle(rr);
            vpi_release_handle(r);
        }
        printf("\n");
    }
    vpiHandle mem = H("t.mem");
    for (vpiHandle it = vpi_iterate(vpiReg, mem); vpiHandle e = vpi_scan(it);) {
        printf("mem elem %s = %s\n", vpi_get_str(vpiFullName, e), get(e, vpiHexStrVal).c_str());
        vpi_release_handle(e);
    }
    printf("mem[2] %s via index %s\n", get(H("t.mem[2]"), vpiHexStrVal).c_str(),
           get(vpi_handle_by_index(mem, 3), vpiHexStrVal).c_str());
    printf("r8[7:4] %s r8[0] %s\n", get(H("t.r8[7:4]"), vpiHexStrVal).c_str(),
           get(H("t.r8[0]"), vpiBinStrVal).c_str());
    printf("wide[67:60] %s\n", get(H("t.wide[67:60]"), vpiHexStrVal).c_str());
    printf("missing %d bad index %d\n", H("t.nope") != nullptr, H("t.mem[9]") != nullptr);

    // writes
    put(r8, vpiIntVal, 0x3c, nullptr);
    printf("after int put: %s need=%d\n", get(r8, vpiHexStrVal).c_str(), VerilatedVpi::evalNeeded());
    VerilatedVpi::clearEvalNeeded();
    put(r8, vpiHexStrVal, 0, "f0");
    printf("after hex put: %s\n", get(r8, vpiHexStrVal).c_str());
    put(r8, vpiBinStrVal, 0, "1010_0101");
    printf("after bin put: %s\n", get(r8, vpiHexStrVal).c_str());
    put(r8, vpiDecStrVal, 0, "77");
    printf("after dec put: %s\n", get(r8, vpiHexStrVal).c_str());
    s_vpi_vecval vec[3] = {{0x89abcdef, 0}, {0x01234567, 0}, {0x3f, 0}};
    s_vpi_value vv;
    vv.format = vpiVectorVal;
    vv.value.vector = vec;
    vpi_put_value(wide, &vv, nullptr, vpiNoDelay);
    printf("after vec put: %s\n", get(wide, vpiHexStrVal).c_str());
    put(H("t.mem[2]"), vpiIntVal, 0xd, nullptr);
    printf("mem[2] after put %s\n", get(H("t.mem[2]"), vpiHexStrVal).c_str());
    put(H("t.r8[7:4]"), vpiIntVal, 0x9, nullptr);
    printf("r8 after part put %s\n", get(r8, vpiHexStrVal).c_str());
    s_vpi_value rv;
    rv.format = vpiRealVal;
    rv.value.real = 2.25;
    vpi_put_value(rl, &rv, nullptr, vpiNoDelay);
    printf("rl after put %s\n", get(rl, vpiRealVal).c_str());
    put(s16, vpiIntVal, -7, nullptr);
    printf("s16 after put %s\n", get(s16, vpiIntVal).c_str());
    // inertial: held until doInertialPuts
    put(r8, vpiIntVal, 0x11, nullptr, vpiInertialDelay);
    printf("inertial held: %s", get(r8, vpiHexStrVal).c_str());
    VerilatedVpi::doInertialPuts();
    printf(" applied: %s\n", get(r8, vpiHexStrVal).c_str());
    topp->eval();

    // force and release
    put(r8, vpiIntVal, 0x77, nullptr, vpiForceFlag);
    printf("forced: %s", get(r8, vpiHexStrVal).c_str());
    topp->eval();
    printf(" after eval: %s", get(r8, vpiHexStrVal).c_str());
    put(r8, vpiIntVal, 0, nullptr, vpiReleaseFlag);
    topp->eval();
    printf(" released: %s\n", get(r8, vpiHexStrVal).c_str());

    // callbacks
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    s_vpi_value sup;
    sup.format = vpiSuppressVal;
    cb.reason = cbValueChange;
    cb.cb_rtn = value_cb;
    cb.obj = H("t.cnt");
    cb.value = &sup;
    vpiHandle vcb = vpi_register_cb(&cb);
    s_vpi_time dt = {vpiSimTime, 0, 5, 0};
    s_cb_data tcb;
    memset(&tcb, 0, sizeof tcb);
    tcb.reason = cbAfterDelay;
    tcb.cb_rtn = timed_cb;
    tcb.time = &dt;
    vpi_register_cb(&tcb);
    printf("deadline %llu has timed %d\n", (unsigned long long)VerilatedVpi::cbNextDeadline(),
           VerilatedVpi::hasCbs(cbAfterDelay));

    topp->clk = 0;
    while (!contextp->gotFinish() && contextp->time() < 100) {
        contextp->timeInc(1);
        topp->clk = !topp->clk;
        topp->eval();
        VerilatedVpi::callValueCbs();
        VerilatedVpi::callTimedCbs();
        if (changes == 3 && vcb) {
            vpi_remove_cb(vcb);
            vcb = nullptr;
            printf("removed value cb at %llu\n", (unsigned long long)contextp->time());
        }
    }
    topp->final();
    return 0;
}
