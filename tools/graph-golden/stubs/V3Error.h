// Stub of Verilator's V3Error.h for the graph-golden driver.  Only what V3Graph needs.
// EC_ERROR text is captured in GoldenLog::text() so the driver can print it.
// Errors/warnings are recorded to a global log (so the driver can report them) and
// fatal errors abort.
#pragma once
#include "verilatedos.h"
#include <bitset>
#include <cassert>
#include <cstring>
#include <strings.h>
#include <cstdio>
#include <cstdlib>
#include <iostream>
#include <mutex>
#include <sstream>
#include <string>
using std::string;
using namespace std::string_literals;

enum class V3ErrorCode { EC_ERROR, EC_FATALSRC };
struct GoldenFatal {};
struct GoldenLog {
    static int& count() {
        static int c = 0;
        return c;
    }
    static std::string& text() {
        static std::string t;
        return t;
    }
    static int& errors() {  // EC_ERROR only (warnings are not errors)
        static int c = 0;
        return c;
    }
};
class V3Error {
public:
    struct S {
        std::mutex m_mutex;
    };
    static S& s() {
        static S x;
        return x;
    }
    static std::ostringstream& v3errorStr() {
        static std::ostringstream o;
        return o;
    }
    static V3ErrorCode& cur() {
        static V3ErrorCode c;
        return c;
    }
    static void v3errorPrep(V3ErrorCode c) {
        cur() = c;
        v3errorStr().str("");
    }
    static void v3errorPrepFileLine(V3ErrorCode c, const char*, int) { v3errorPrep(c); }
    static void v3errorEnd(std::ostringstream& s, const string&, void*) {
        ++GoldenLog::count();
        if (cur() == V3ErrorCode::EC_ERROR) {
            ++GoldenLog::errors();
            GoldenLog::text() += s.str();
        }
        if (cur() == V3ErrorCode::EC_FATALSRC) {
            throw GoldenFatal{};  // the driver prints FATAL and carries on
        }
        // Non-fatal diagnostics are counted only (see GoldenLog).
    }
    static string lineStr(const char*, int) { return ""; }
};
inline void v3errorEnd(std::ostringstream& s) { V3Error::v3errorEnd(s, "", nullptr); }
[[noreturn]] inline void v3errorEndFatal(std::ostringstream& s) {
    V3Error::v3errorEnd(s, "", nullptr);
    throw GoldenFatal{};
}
#define v3errorBuildMessage(prep, msg) \
    (prep, static_cast<std::ostringstream&>(V3Error::v3errorStr() << msg))
#define v3warnCode(code, msg) v3errorEnd(v3errorBuildMessage(V3Error::v3errorPrep(code), msg))
#define v3warnCodeFatal(code, msg) \
    v3errorEndFatal(v3errorBuildMessage(V3Error::v3errorPrep(code), msg))
#define v3warn(code, msg) v3warnCode(V3ErrorCode::code, msg)
#define v3error(msg) v3warnCode(V3ErrorCode::EC_ERROR, msg)
#define v3fatalSrc(msg) \
    v3errorEndFatal(v3errorBuildMessage( \
        V3Error::v3errorPrepFileLine(V3ErrorCode::EC_FATALSRC, __FILE__, __LINE__), msg))
#define UINFO(level, stmsg) \
    do { \
    } while (false)
#define UASSERT(condition, stmsg) \
    do { \
        if (VL_UNCOVERABLE(!(condition))) v3fatalSrc(stmsg); \
    } while (false)
#define UDEBUGONLY(stmts) \
    do { \
        if (false) { stmts } \
    } while (false)
#define UASSERT_OBJ(condition, obj, stmsg) \
    do { \
        if (VL_UNCOVERABLE(!(condition))) (obj)->v3fatalSrc(stmsg); \
    } while (false)
#define UASSERT_SELFTEST(got, exp) \
    do { \
        const auto g = (got); \
        const decltype(g) e{exp}; \
        UASSERT(g == e, "Self-test failed '" #got "==" #exp "'"); \
    } while (false)
inline int debug() { return 0; }
#define VL_DEFINE_DEBUG_FUNCTIONS
class FileLine {
public:
    void v3errorEnd(std::ostringstream& s) { V3Error::v3errorEnd(s, "", nullptr); }
};
