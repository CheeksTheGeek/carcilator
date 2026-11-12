// A stand-in for Verilator's verilated.h for the C++ VPI tests (`carcilator-vpi/src/shim.rs`).
// The model is Rust; every call below forwards to a `carc_shim_*` function of the executable.
#ifndef CARCILATOR_VERILATED_H
#define CARCILATOR_VERILATED_H
#include "svdpi.h"

#include <sys/stat.h>
#include <algorithm>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <memory>
#include <utility>
#include <vector>
#include <string>
#include <vector>
#include <cstddef>
#include <cstdint>

using namespace std::literals;

#ifndef VERILATOR_VERSION_INTEGER
#define VERILATOR_VERSION_INTEGER 5053000
#endif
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
void carc_shim_set_legacy_time(uint64_t (*f)(void));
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
size_t carc_shim_var_get(const char* name, uint64_t* out, size_t n);
int carc_shim_var_set(const char* name, const uint64_t* v, size_t n);
void carc_shim_register_sync(void (*push)(void), void (*pull)(void));
void carc_shim_command_args(int argc, const char* const* argv);
unsigned carc_shim_threads(void);
void carc_shim_set_threads(unsigned n);
void carc_shim_set_fatal_on_error(int f);
int carc_shim_error_count(void);
void carc_shim_set_error_count(int n);
void carc_shim_set_error_limit(int n);
void carc_shim_set_rand_reset(int n);
void carc_shim_set_rand_seed(int n);
int carc_shim_rand_seed(void);
void carc_shim_trace_ever_on(int f);
void carc_shim_cov_write(const char* path);
void carc_shim_scopes_dump(void);
void carc_shim_set_quiet(int flag);
int carc_shim_quiet(void);
void carc_shim_internals_dump(void);
int carc_shim_ctx_new(void);
void carc_shim_ctx_bind(int id);
void carc_shim_ctx_delete(int id);
void carc_shim_ctx_set_assert_on(int id, int flag);
int carc_shim_ctx_assert_on(int id);
void carc_shim_ctx_command_args_add(int id, int argc, const char* const* argv);
const char* carc_shim_timeunit_string(void);
const char* carc_shim_timeprecision_string(void);
int carc_shim_plus_match(const char* prefix, char* out, size_t cap);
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

typedef uint8_t CData;
typedef uint16_t SData;
typedef uint32_t IData;
typedef uint64_t QData;
typedef uint32_t EData;
typedef uint32_t WData;
typedef uint8_t vluint8_t;
typedef uint16_t vluint16_t;
typedef uint32_t vluint32_t;
typedef uint64_t vluint64_t;
typedef int8_t vlsint8_t;
typedef int16_t vlsint16_t;
typedef int32_t vlsint32_t;
typedef int64_t vlsint64_t;

#define VL_IN8(n, l, h) CData n
#define VL_IN16(n, l, h) SData n
#define VL_IN(n, l, h) IData n
#define VL_IN64(n, l, h) QData n
#define VL_OUT8(n, l, h) CData n
#define VL_OUT16(n, l, h) SData n
#define VL_OUT(n, l, h) IData n
#define VL_OUT64(n, l, h) QData n

// A wide value, the way Verilator lays it out: 32-bit words, least significant first.
template <std::size_t N> struct VlWide {
    uint32_t m_storage[N];
    VlWide() { std::memset(m_storage, 0, sizeof(m_storage)); }
    uint32_t& at(std::size_t i) { return m_storage[i]; }
    const uint32_t& at(std::size_t i) const { return m_storage[i]; }
    uint32_t& operator[](std::size_t i) { return m_storage[i]; }
    const uint32_t& operator[](std::size_t i) const { return m_storage[i]; }
    uint32_t* data() { return m_storage; }
    const uint32_t* data() const { return m_storage; }
    static constexpr std::size_t size() { return N; }
};

class VerilatedContext;
class VerilatedCov;

// The legacy `double sc_time_stamp()` a testbench may define (`VerilatedContext::time()`).
extern double sc_time_stamp() __attribute__((weak));
namespace {
struct CarcLegacyTime {
    static uint64_t get() { return static_cast<uint64_t>(sc_time_stamp()); }
    CarcLegacyTime() { if (&sc_time_stamp) carc_shim_set_legacy_time(&CarcLegacyTime::get); }
} carcLegacyTime;
}  // namespace

struct Verilated {
    static void scopesDump();
    static void internalsDump();
    static void fatalOnVpiError(bool flag) { carc_shim_fatal_on_vpi_error(flag); }
    static void debug(int) {}
    static int debug() { return 0; }
    static void mkdir(const char* dirname);
    static void randReset(int val) { carc_shim_set_rand_reset(val); }
    static void randSeed(int val) { carc_shim_set_rand_seed(val); }
    static void calcUnusedSigs(bool) {}
    static void traceEverOn(bool flag) { carc_shim_trace_ever_on(flag); }
    static void commandArgs(int argc, const char* const* argv) {
        carc_shim_command_args(argc, argv);
    }
    static void commandArgs(int argc, char** argv) {
        carc_shim_command_args(argc, argv);
    }
    static const char* commandArgsPlusMatch(const char* prefixp) {
        static char buf[512];
        return carc_shim_plus_match(prefixp, buf, sizeof(buf)) ? buf : "";
    }
    static bool gotFinish() { return carc_shim_got_finish() != 0; }
    static void gotFinish(bool flag) { carc_shim_set_got_finish(flag); }
    static bool gotError() { return carc_shim_got_error() != 0; }
    static void fatalOnError(bool flag) { carc_shim_set_fatal_on_error(flag); }
    static void errorLimit(int val) { carc_shim_set_error_limit(val); }
    static int errorCount() { return carc_shim_error_count(); }
    static void errorCountInc() { carc_shim_set_error_count(carc_shim_error_count() + 1); }
    static void quiet(bool flag) { carc_shim_set_quiet(flag); }
    static bool quiet() { return carc_shim_quiet() != 0; }
    static void flushCall() { fflush(stdout); }
    static void runFlushCallbacks() { fflush(stdout); }
    // Exit callbacks (`Verilated::addExitCb`): run once by `runExitCallbacks`, which a fatal error
    // calls in Verilator; a testbench that also calls its own wrap-up gets no second run.
    typedef void (*VoidPCb)(void*);
    static void addExitCb(VoidPCb cb, void* datap) { exitCbs().push_back({cb, datap}); }
    static void removeExitCb(VoidPCb cb, void* datap) {
        auto& v = exitCbs();
        for (auto it = v.begin(); it != v.end(); ++it)
            if (it->first == cb && it->second == datap) { v.erase(it); return; }
    }
    static void runExitCallbacks() {
        auto v = exitCbs();
        exitCbs().clear();
        for (auto& e : v) e.first(e.second);
    }
    static std::vector<std::pair<VoidPCb, void*>>& exitCbs() {
        static std::vector<std::pair<VoidPCb, void*>> v;
        return v;
    }
    static void endOfEval(void*) {}
    static void endOfThreadMTask(void*) {}
    static int mtaskId() { return 0; }
    static const char* productName() { return "Verilator"; }
    static const char* productVersion() { return "5.053 devel"; }
    static VerilatedContext* threadContextp();
    static void threadContextp(VerilatedContext* contextp);
    static VerilatedContext* defaultContextp();
    static uint64_t time() { return carc_shim_time(); }
    static int timeunit() { return carc_shim_timeunit(); }
    static int timeprecision() { return carc_shim_timeprecision(); }
};

// `VerilatedCov`: the coverage database is the Rust context's.
class VerilatedCov {
public:
    void write(const char* filenamep = "coverage.dat") { carc_shim_cov_write(filenamep); }
    void write(const std::string& filename) { carc_shim_cov_write(filename.c_str()); }
    void forcePerInstance(bool) {}
    void zero() {}
    void clear() {}
    void clearNonMatch(const char*) {}
    static const char* defaultFilename() { return "coverage.dat"; }
};
typedef VerilatedCov VerilatedCovContext;

class VerilatedContext {
public:
    VerilatedContext() : m_id(carc_shim_ctx_new()) {}
    ~VerilatedContext() { carc_shim_ctx_delete(m_id); }
    VerilatedContext(const VerilatedContext&) = delete;
    VerilatedContext& operator=(const VerilatedContext&) = delete;
    // A model built on this context (or the default context): its calls reach the running model.
    void carcBind() { carc_shim_ctx_bind(m_id); }
    void commandArgs(int argc, const char** argv) { carc_shim_command_args(argc, argv); }
    void commandArgs(int argc, char** argv) { carc_shim_command_args(argc, argv); }
    void commandArgsAdd(int argc, const char** argv) {
        carc_shim_ctx_command_args_add(m_id, argc, argv);
    }
    void commandArgsAdd(int argc, char** argv) {
        carc_shim_ctx_command_args_add(m_id, argc, argv);
    }
    const char* commandArgsPlusMatch(const char* prefixp) {
        return Verilated::commandArgsPlusMatch(prefixp);
    }
    void debug(int) {}
    int debug() const { return 0; }
    void fatalOnVpiError(bool flag) { carc_shim_fatal_on_vpi_error(flag); }
    void fatalOnError(bool flag) { carc_shim_set_fatal_on_error(flag); }
    void errorLimit(int val) { carc_shim_set_error_limit(val); }
    int errorCount() const { return carc_shim_error_count(); }
    void errorCount(int val) { carc_shim_set_error_count(val); }
    void errorCountInc() { carc_shim_set_error_count(carc_shim_error_count() + 1); }
    void threads(unsigned n) { carc_shim_set_threads(n); }
    unsigned threads() const { return carc_shim_threads(); }
    void useNumaAssign(bool) {}
    bool useNumaAssign() const { return false; }
    void quiet(bool flag) { carc_shim_set_quiet(flag); }
    bool quiet() const { return carc_shim_quiet() != 0; }
    void calcUnusedSigs(bool) {}
    void assertOn(bool flag) { carc_shim_ctx_set_assert_on(m_id, flag); }
    bool assertOn() const { return carc_shim_ctx_assert_on(m_id) != 0; }
    void traceEverOn(bool flag) { carc_shim_trace_ever_on(flag); }
    void randReset(int val) { carc_shim_set_rand_reset(val); }
    void randSeed(int val) { carc_shim_set_rand_seed(val); }
    int randSeed() const { return carc_shim_rand_seed(); }
    void internalsDump() const { Verilated::internalsDump(); }
    void scopesDump() const { Verilated::scopesDump(); }
    uint64_t time() const { return carc_shim_time(); }
    void time(uint64_t t) { carc_shim_set_time(t); }
    void timeInc(uint64_t add) { carc_shim_time_inc(add); }
    int timeunit() const { return carc_shim_timeunit(); }
    int timeprecision() const { return carc_shim_timeprecision(); }
    const char* timeunitString() const { return carc_shim_timeunit_string(); }
    const char* timeprecisionString() const { return carc_shim_timeprecision_string(); }
    bool gotFinish() const { return carc_shim_got_finish() != 0; }
    void gotFinish(bool flag) { carc_shim_set_got_finish(flag); }
    bool gotError() const { return carc_shim_got_error() != 0; }
    VerilatedCov* coveragep() { return &m_cov; }
    const char* productName() const { return Verilated::productName(); }
    const char* productVersion() const { return Verilated::productVersion(); }
private:
    int m_id;
    VerilatedCov m_cov;
};

inline void Verilated::scopesDump() { carc_shim_scopes_dump(); }
inline void Verilated::internalsDump() { carc_shim_internals_dump(); }
inline void Verilated::mkdir(const char* dirname) { ::mkdir(dirname, 0777); }
inline VerilatedContext* Verilated::defaultContextp() {
    static VerilatedContext s_default;
    s_default.carcBind();
    return &s_default;
}
inline VerilatedContext* Verilated::threadContextp() { return defaultContextp(); }
inline void Verilated::threadContextp(VerilatedContext*) {}

class VerilatedModel {
public:
    explicit VerilatedModel(VerilatedContext& context) : m_contextp(&context) {
        context.carcBind();
    }
    virtual ~VerilatedModel() {}
    VerilatedContext* contextp() const { return m_contextp; }
    virtual const char* name() const = 0;
    virtual const char* hierName() const = 0;
    virtual const char* modelName() const = 0;
    virtual unsigned threads() const { return 1; }
private:
    VerilatedContext* m_contextp;
};

// The ports of a model. The C++ object keeps the values a test reads and writes in plain members
// (as Verilator's model does); `push` hands the changed inputs to the Rust model and `pull`
// reads every port back, around each call that can observe or change the model.
struct CarcPortDesc {
    const char* name;
    void* field;
    std::size_t bytes;
    std::size_t limbs;
    bool input;
    bool var;  // a public variable (reached through the VPI table), not a top port
};

class CarcPorts {
public:
    void add(const char* name, void* field, std::size_t bytes, std::size_t limbs, bool input,
             bool var = false) {
        m_d.push_back(CarcPortDesc{name, field, bytes, limbs, input, var});
        m_shadow.emplace_back(bytes, 0);
    }
    void push() {
        for (std::size_t i = 0; i < m_d.size(); i++) {
            const CarcPortDesc& p = m_d[i];
            if (!p.input) continue;
            if (std::memcmp(p.field, m_shadow[i].data(), p.bytes) == 0) continue;
            std::vector<uint64_t> v(p.limbs, 0);
            std::memcpy(v.data(), p.field, p.bytes);
            if (p.var) carc_shim_var_set(p.name, v.data(), p.limbs);
            else carc_shim_port_set(p.name, v.data(), p.limbs);
            std::memcpy(m_shadow[i].data(), p.field, p.bytes);
        }
    }
    void pull() {
        for (std::size_t i = 0; i < m_d.size(); i++) {
            const CarcPortDesc& p = m_d[i];
            std::vector<uint64_t> v(p.limbs, 0);
            if (p.var) carc_shim_var_get(p.name, v.data(), p.limbs);
            else carc_shim_port_get(p.name, v.data(), p.limbs);
            std::memcpy(p.field, v.data(), p.bytes);
            std::memcpy(m_shadow[i].data(), p.field, p.bytes);
        }
    }
private:
    std::vector<CarcPortDesc> m_d;
    std::vector<std::vector<uint8_t>> m_shadow;
};

#endif
