// A stand-in for Verilator's verilated.h for the C++ VPI tests (`carcilator-vpi/src/shim.rs`).
// The model is Rust; every call below forwards to a `carc_shim_*` function of the executable.
#ifndef CARCILATOR_VERILATED_H
#define CARCILATOR_VERILATED_H
#include "svdpi.h"

#include <algorithm>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <memory>
#include <string>

using namespace std::literals;

#ifndef VL_STRINGIFY
#define VL_STRINGIFY(x) VL_STRINGIFY2(x)
#define VL_STRINGIFY2(x) #x
#endif
#define VL_UNLIKELY(x) __builtin_expect(!!(x), 0)
#define VL_LIKELY(x) __builtin_expect(!!(x), 1)
#define VL_DO_DANGLING(stmt, ptr) do { stmt; (ptr) = nullptr; } while (false)
#define VL_NO_LEGACY
#ifndef VM_TRACE
#define VM_TRACE 0
#endif
#ifndef VM_COVERAGE
#define VM_COVERAGE 0
#endif

extern "C" {
void carc_shim_eval_step(void);
void carc_shim_eval_end_step(void);
void carc_shim_eval(void);
void carc_shim_final(void);
int carc_shim_events_pending(void);
uint64_t carc_shim_next_time_slot(void);
size_t carc_shim_port_get(const char* name, uint64_t* out, size_t n);
int carc_shim_port_set(const char* name, const uint64_t* v, size_t n);
uint64_t carc_shim_time(void);
void carc_shim_set_time(uint64_t t);
void carc_shim_time_inc(uint64_t add);
int carc_shim_got_finish(void);
void carc_shim_set_got_finish(int f);
int carc_shim_got_error(void);
void carc_shim_fatal_on_vpi_error(int f);
int carc_shim_timeunit(void);
int carc_shim_timeprecision(void);
void carc_shim_fatal(const char* file, int line, const char* msg);
void carc_shim_stop(const char* file, int line);
int carc_vpi_print(const char* text);
}

inline int carc_vprintf(const char* fmt, va_list ap) {
    va_list ap2;
    va_copy(ap2, ap);
    const int n = vsnprintf(nullptr, 0, fmt, ap2);
    va_end(ap2);
    if (n < 0) return 0;
    std::string buf(static_cast<size_t>(n) + 1, '\0');
    vsnprintf(&buf[0], buf.size(), fmt, ap);
    return carc_vpi_print(buf.c_str());
}
inline int carc_printf(const char* fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    const int n = carc_vprintf(fmt, ap);
    va_end(ap);
    return n;
}
#define VL_PRINTF carc_printf
#define VL_PRINTF_MT carc_printf
#define VL_SNPRINTF snprintf

inline uint64_t vl_time_stamp64() { return carc_shim_time(); }

inline void vl_fatal(const char* filename, int linenum, const char* hier, const char* msg) {
    (void)hier;
    carc_shim_fatal(filename, linenum, msg);
}
inline void vl_stop(const char* filename, int linenum, const char* hier) {
    (void)hier;
    carc_shim_stop(filename, linenum);
}
inline void vl_finish(const char* filename, int linenum, const char* hier) {
    (void)filename; (void)linenum; (void)hier;
    carc_shim_set_got_finish(1);
}

struct Verilated {
    static void scopesDump();
    static void internalsDump();
    static void fatalOnVpiError(bool flag) { carc_shim_fatal_on_vpi_error(flag); }
    static void commandArgs(int, const char* const*) {}
    static void commandArgs(int, char**) {}
};

class VerilatedContext {
public:
    VerilatedContext() {}
    ~VerilatedContext() {}
    void commandArgs(int, const char**) {}
    void commandArgs(int, char**) {}
    void debug(int) {}
    int debug() const { return 0; }
    void fatalOnVpiError(bool flag) { carc_shim_fatal_on_vpi_error(flag); }
    void traceEverOn(bool) {}
    void randReset(int) {}
    void randSeed(int) {}
    void internalsDump() const { Verilated::internalsDump(); }
    void scopesDump() const { Verilated::scopesDump(); }
    uint64_t time() const { return carc_shim_time(); }
    void time(uint64_t t) { carc_shim_set_time(t); }
    void timeInc(uint64_t add) { carc_shim_time_inc(add); }
    int timeunit() const { return carc_shim_timeunit(); }
    int timeprecision() const { return carc_shim_timeprecision(); }
    bool gotFinish() const { return carc_shim_got_finish() != 0; }
    void gotFinish(bool flag) { carc_shim_set_got_finish(flag); }
    bool gotError() const { return carc_shim_got_error() != 0; }
};

class VerilatedModel {
public:
    explicit VerilatedModel(VerilatedContext& context) : m_contextp(&context) {}
    virtual ~VerilatedModel() {}
    VerilatedContext* contextp() const { return m_contextp; }
    virtual const char* name() const = 0;
    virtual const char* hierName() const = 0;
    virtual const char* modelName() const = 0;
private:
    VerilatedContext* m_contextp;
};

// A port of the model: reads and writes go to the Rust model by name.
class CarcPort {
public:
    explicit CarcPort(const char* name) : m_name(name) {}
    operator uint64_t() const {
        uint64_t v[2] = {0, 0};
        carc_shim_port_get(m_name, v, 2);
        return v[0];
    }
    CarcPort& operator=(uint64_t v) {
        const uint64_t w[2] = {v, 0};
        carc_shim_port_set(m_name, w, 2);
        return *this;
    }
    CarcPort& operator=(const CarcPort& o) { return *this = static_cast<uint64_t>(o); }
    CarcPort(const CarcPort&) = default;
private:
    const char* m_name;
};

#endif
