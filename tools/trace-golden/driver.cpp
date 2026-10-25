// Oracle driver for crates/carcilator-trace.
//
// Replays a scenario file (see tools/trace-golden/gen.py and
// crates/carcilator-trace/tests/scenarios/*.scn) against the UNMODIFIED Verilator
// 5.053 trace writers (VerilatedVcd / VerilatedFst / VerilatedSaif), registering
// its own init/full/chg callbacks exactly like generated model code does.
//
// Usage: driver <scenario.scn> <vcd|fst|saif> <out-file>
//
// Scenario grammar (one directive per line, '#' starts a comment):
//   timeunit <str>                 set_time_unit
//   timeres <str>                  set_time_resolution
//   dumpvars <level> <hier>        dumpvars
//   codes <n>                      number of trace codes the init callback reserves
//   enum <dtypenum> <name> <minValbits> <n> <lit> <val> ...   (FST only)
//   push <name> <type> <left> <right>
//   pop
//   decl <code> <name> <form> <msb> <lsb> <arraynum> <kind> <dir> <type> <dtypenum>
//   dump <time>                    starts a dump step (first is a full dump)
//   v <code> <hex>                 integer value (any width, hex digits)
//   d <code> <hex16>               double, as IEEE-754 bit pattern
//   e <code>                       event triggered
//   flush                          flush()
//   close                          close()
// Names must not contain spaces.  "-" stands for the empty string.

#include "verilated.h"
#include "verilated_fst_c.h"
#include "verilated_saif_c.h"
#include "verilated_vcd_c.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iostream>
#include <map>
#include <sstream>
#include <string>
#include <vector>

enum class Form { EVENT, BIT, BUS, QUAD, WIDE, DOUBLE };

struct Decl {
    uint32_t code;
    std::string name;
    Form form;
    int msb, lsb, arraynum;
    VerilatedTraceSigKind kind;
    VerilatedTraceSigDirection dir;
    VerilatedTraceSigType type;
    int dtypenum;
    int bits() const { return (msb > lsb ? msb - lsb : lsb - msb) + 1; }
};

struct Op {  // init-phase operation, replayed from the init callback
    enum K { PUSH, POP, DECL, ENUM } k;
    std::string name;
    VerilatedTracePrefixType ptype = VerilatedTracePrefixType::SCOPE_MODULE;
    int left = 0, right = 0;
    Decl decl{};
    // enum
    int dtypenum = 0;
    unsigned minValbits = 0;
    std::vector<std::string> lits, vals;
};

struct Val {
    char k;  // 'v' 'd' 'e'
    uint32_t code;
    std::vector<uint32_t> words;  // little-endian 32-bit words
    double dbl = 0;
};

struct Step {
    uint64_t time;
    std::vector<Val> vals;
};

struct Scenario {
    std::vector<Op> ops;
    std::vector<Step> steps;
    std::map<uint32_t, Decl> declByCode;  // first decl per code
    uint32_t codes = 0;
};

static std::string un(const std::string& s) { return s == "-" ? std::string{} : s; }

static VerilatedTracePrefixType parsePType(const std::string& s) {
    if (s == "module") return VerilatedTracePrefixType::SCOPE_MODULE;
    if (s == "interface") return VerilatedTracePrefixType::SCOPE_INTERFACE;
    if (s == "array_packed") return VerilatedTracePrefixType::ARRAY_PACKED;
    if (s == "array_unpacked") return VerilatedTracePrefixType::ARRAY_UNPACKED;
    if (s == "rootio_wrapper") return VerilatedTracePrefixType::ROOTIO_WRAPPER;
    if (s == "struct_packed") return VerilatedTracePrefixType::STRUCT_PACKED;
    if (s == "struct_unpacked") return VerilatedTracePrefixType::STRUCT_UNPACKED;
    if (s == "union_packed") return VerilatedTracePrefixType::UNION_PACKED;
    std::fprintf(stderr, "bad prefix type %s\n", s.c_str());
    std::exit(2);
}
static Form parseForm(const std::string& s) {
    if (s == "event") return Form::EVENT;
    if (s == "bit") return Form::BIT;
    if (s == "bus") return Form::BUS;
    if (s == "quad") return Form::QUAD;
    if (s == "wide") return Form::WIDE;
    if (s == "double") return Form::DOUBLE;
    std::fprintf(stderr, "bad form %s\n", s.c_str());
    std::exit(2);
}
static VerilatedTraceSigKind parseKind(const std::string& s) {
    using K = VerilatedTraceSigKind;
    static const std::map<std::string, K> m
        = {{"parameter", K::PARAMETER}, {"supply0", K::SUPPLY0}, {"supply1", K::SUPPLY1},
           {"tri", K::TRI},             {"tri0", K::TRI0},       {"tri1", K::TRI1},
           {"triand", K::TRIAND},       {"trior", K::TRIOR},     {"trireg", K::TRIREG},
           {"wire", K::WIRE},           {"var", K::VAR}};
    return m.at(s);
}
static VerilatedTraceSigDirection parseDir(const std::string& s) {
    using D = VerilatedTraceSigDirection;
    static const std::map<std::string, D> m
        = {{"none", D::NONE}, {"input", D::INPUT}, {"output", D::OUTPUT}, {"inout", D::INOUT}};
    return m.at(s);
}
static VerilatedTraceSigType parseType(const std::string& s) {
    using T = VerilatedTraceSigType;
    static const std::map<std::string, T> m
        = {{"double", T::DOUBLE}, {"integer", T::INTEGER}, {"bit", T::BIT},
           {"logic", T::LOGIC},   {"int", T::INT},         {"shortint", T::SHORTINT},
           {"longint", T::LONGINT}, {"byte", T::BYTE},     {"event", T::EVENT},
           {"time", T::TIME}};
    return m.at(s);
}

static std::vector<uint32_t> parseHex(const std::string& hex) {
    // little-endian 32-bit words from a big-endian hex string
    std::vector<uint32_t> w;
    int n = static_cast<int>(hex.size());
    for (int end = n; end > 0; end -= 8) {
        int beg = end - 8 < 0 ? 0 : end - 8;
        w.push_back(static_cast<uint32_t>(std::stoul(hex.substr(beg, end - beg), nullptr, 16)));
    }
    return w;
}

static Scenario g_sc;
static std::string g_timeunit, g_timeres;
static std::vector<std::pair<int, std::string>> g_dumpvars;

static void parse(const char* path) {
    std::ifstream in{path};
    if (!in) {
        std::fprintf(stderr, "cannot open %s\n", path);
        std::exit(2);
    }
    std::string line;
    while (std::getline(in, line)) {
        const size_t h = line.find('#');
        if (h != std::string::npos) line.resize(h);
        std::istringstream ss{line};
        std::string cmd;
        if (!(ss >> cmd)) continue;
        if (cmd == "timeunit") {
            ss >> g_timeunit;
        } else if (cmd == "timeres") {
            ss >> g_timeres;
        } else if (cmd == "dumpvars") {
            int lvl;
            std::string hier;
            ss >> lvl >> hier;
            g_dumpvars.emplace_back(lvl, un(hier));
        } else if (cmd == "codes") {
            ss >> g_sc.codes;
        } else if (cmd == "enum") {
            Op op;
            op.k = Op::ENUM;
            unsigned n;
            ss >> op.dtypenum >> op.name >> op.minValbits >> n;
            for (unsigned i = 0; i < n; ++i) {
                std::string l, v;
                ss >> l >> v;
                op.lits.push_back(l);
                op.vals.push_back(v);
            }
            g_sc.ops.push_back(op);
        } else if (cmd == "push") {
            Op op;
            op.k = Op::PUSH;
            std::string t;
            ss >> op.name >> t >> op.left >> op.right;
            op.name = un(op.name);
            op.ptype = parsePType(t);
            g_sc.ops.push_back(op);
        } else if (cmd == "pop") {
            Op op;
            op.k = Op::POP;
            g_sc.ops.push_back(op);
        } else if (cmd == "decl") {
            Op op;
            op.k = Op::DECL;
            std::string form, kind, dir, type;
            ss >> op.decl.code >> op.decl.name >> form >> op.decl.msb >> op.decl.lsb
                >> op.decl.arraynum >> kind >> dir >> type >> op.decl.dtypenum;
            op.decl.name = un(op.decl.name);
            op.decl.form = parseForm(form);
            op.decl.kind = parseKind(kind);
            op.decl.dir = parseDir(dir);
            op.decl.type = parseType(type);
            g_sc.declByCode.emplace(op.decl.code, op.decl);
            g_sc.ops.push_back(op);
        } else if (cmd == "dump") {
            Step s;
            ss >> s.time;
            g_sc.steps.push_back(s);
        } else if (cmd == "v" || cmd == "d" || cmd == "e") {
            Val v;
            v.k = cmd[0];
            ss >> v.code;
            if (v.k == 'v') {
                std::string hex;
                ss >> hex;
                v.words = parseHex(hex);
            } else if (v.k == 'd') {
                std::string hex;
                ss >> hex;
                const uint64_t bits = std::stoull(hex, nullptr, 16);
                std::memcpy(&v.dbl, &bits, sizeof(bits));
            }
            g_sc.steps.back().vals.push_back(v);
        } else if (cmd == "flush" || cmd == "close") {
            Step s;
            s.time = cmd == "flush" ? ~0ULL : ~1ULL;  // markers, no vals
            g_sc.steps.push_back(s);
        } else {
            std::fprintf(stderr, "unknown directive %s\n", cmd.c_str());
            std::exit(2);
        }
    }
}

// ---- per-format declaration adapters --------------------------------------
static void doDecl(VerilatedVcd* t, const Decl& d) {
    const char* n = d.name.c_str();
    if (d.arraynum < 0) {
        switch (d.form) {
        case Form::EVENT: t->declEvent(d.code, n); break;
        case Form::BIT: t->declBit(d.code, n); break;
        case Form::BUS: t->declBus(d.code, n, d.msb, d.lsb); break;
        case Form::QUAD: t->declQuad(d.code, n, d.msb, d.lsb); break;
        case Form::WIDE: t->declWide(d.code, n, d.msb, d.lsb); break;
        case Form::DOUBLE: t->declDouble(d.code, n); break;
        }
    } else {
        switch (d.form) {
        case Form::EVENT: t->declEventArray(d.code, n, d.arraynum); break;
        case Form::BIT: t->declBitArray(d.code, n, d.arraynum); break;
        case Form::BUS: t->declBusArray(d.code, n, d.arraynum, d.msb, d.lsb); break;
        case Form::QUAD: t->declQuadArray(d.code, n, d.arraynum, d.msb, d.lsb); break;
        case Form::WIDE: t->declWideArray(d.code, n, d.arraynum, d.msb, d.lsb); break;
        case Form::DOUBLE: t->declDoubleArray(d.code, n, d.arraynum); break;
        }
    }
}
static void doDecl(VerilatedSaif* t, const Decl& d) {
    const char* n = d.name.c_str();
    const uint32_t f = 0;
    if (d.arraynum < 0) {
        switch (d.form) {
        case Form::EVENT: t->declEvent(d.code, f, n); break;
        case Form::BIT: t->declBit(d.code, f, n); break;
        case Form::BUS: t->declBus(d.code, f, n, d.msb, d.lsb); break;
        case Form::QUAD: t->declQuad(d.code, f, n, d.msb, d.lsb); break;
        case Form::WIDE: t->declWide(d.code, f, n, d.msb, d.lsb); break;
        case Form::DOUBLE: t->declDouble(d.code, f, n); break;
        }
    } else {
        switch (d.form) {
        case Form::EVENT: t->declEventArray(d.code, f, n, d.arraynum); break;
        case Form::BIT: t->declBitArray(d.code, f, n, d.arraynum); break;
        case Form::BUS: t->declBusArray(d.code, f, n, d.arraynum, d.msb, d.lsb); break;
        case Form::QUAD: t->declQuadArray(d.code, f, n, d.arraynum, d.msb, d.lsb); break;
        case Form::WIDE: t->declWideArray(d.code, f, n, d.arraynum, d.msb, d.lsb); break;
        case Form::DOUBLE: t->declDoubleArray(d.code, f, n, d.arraynum); break;
        }
    }
}
static void doDecl(VerilatedFst* t, const Decl& d) {
    const char* n = d.name.c_str();
    if (d.arraynum < 0) {
        switch (d.form) {
        case Form::EVENT: t->declEvent(d.code, n, d.dtypenum, d.dir, d.kind, d.type); break;
        case Form::BIT: t->declBit(d.code, n, d.dtypenum, d.dir, d.kind, d.type); break;
        case Form::BUS:
            t->declBus(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.msb, d.lsb);
            break;
        case Form::QUAD:
            t->declQuad(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.msb, d.lsb);
            break;
        case Form::WIDE:
            t->declWide(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.msb, d.lsb);
            break;
        case Form::DOUBLE: t->declDouble(d.code, n, d.dtypenum, d.dir, d.kind, d.type); break;
        }
    } else {
        switch (d.form) {
        case Form::EVENT:
            t->declEventArray(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.arraynum);
            break;
        case Form::BIT:
            t->declBitArray(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.arraynum);
            break;
        case Form::BUS:
            t->declBusArray(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.arraynum, d.msb,
                            d.lsb);
            break;
        case Form::QUAD:
            t->declQuadArray(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.arraynum, d.msb,
                             d.lsb);
            break;
        case Form::WIDE:
            t->declWideArray(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.arraynum, d.msb,
                             d.lsb);
            break;
        case Form::DOUBLE:
            t->declDoubleArray(d.code, n, d.dtypenum, d.dir, d.kind, d.type, d.arraynum);
            break;
        }
    }
}

static void doPush(VerilatedVcd* t, const Op& o) { t->pushPrefix(o.name.c_str(), o.ptype); }
static void doPush(VerilatedSaif* t, const Op& o) { t->pushPrefix(o.name.c_str(), o.ptype); }
static void doPush(VerilatedFst* t, const Op& o) {
    t->pushPrefix(o.name.c_str(), o.ptype, o.left, o.right);
}

static void doEnum(VerilatedVcd*, const Op&) {}
static void doEnum(VerilatedSaif*, const Op&) {}
static void doEnum(VerilatedFst* t, const Op& o) {
    std::vector<const char*> names, vals;
    for (auto& s : o.lits) names.push_back(s.c_str());
    for (auto& s : o.vals) vals.push_back(s.c_str());
    t->declDTypeEnum(o.dtypenum, o.name.c_str(), static_cast<uint32_t>(o.lits.size()),
                     o.minValbits, names.data(), vals.data());
}

// ---- callbacks ---------------------------------------------------------------
template <class T>
static void initCb(void* /*userp*/, T* tracep, uint32_t baseCode) {
    if (baseCode != 1) {
        std::fprintf(stderr, "baseCode != 1\n");
        std::exit(2);
    }
    for (const Op& o : g_sc.ops) {
        switch (o.k) {
        case Op::PUSH: doPush(tracep, o); break;
        case Op::POP: tracep->popPrefix(); break;
        case Op::DECL: doDecl(tracep, o.decl); break;
        case Op::ENUM: doEnum(tracep, o); break;
        }
    }
}

static size_t g_stepIdx = 0;  // index into g_sc.steps of the step being dumped

template <class T, bool FULL>
static void dumpCb(void* /*userp*/, typename T::Buffer* bufp) {
    const Step& step = g_sc.steps[g_stepIdx];
    for (const Val& v : step.vals) {
        const Decl& d = g_sc.declByCode.at(v.code);
        uint32_t* const oldp = bufp->oldp(v.code);
        const int bits = d.bits();
        if (v.k == 'e') {
            if (FULL) bufp->fullEventTriggered(oldp);
            else bufp->chgEventTriggered(oldp);
            continue;
        }
        if (v.k == 'd') {
            if (FULL) bufp->fullDouble(oldp, v.dbl);
            else bufp->chgDouble(oldp, v.dbl);
            continue;
        }
        const uint64_t lo = v.words.size() > 0 ? v.words[0] : 0;
        const uint64_t hi = v.words.size() > 1 ? v.words[1] : 0;
        const uint64_t q = lo | (hi << 32);
#define EMIT(NAME, ...) \
    do { \
        if (FULL) bufp->full##NAME(oldp, __VA_ARGS__); \
        else bufp->chg##NAME(oldp, __VA_ARGS__); \
    } while (0)
        switch (d.form) {
        case Form::BIT: EMIT(Bit, static_cast<CData>(lo)); break;
        case Form::BUS:
            if (bits <= 8) EMIT(CData, static_cast<CData>(lo), bits);
            else if (bits <= 16) EMIT(SData, static_cast<SData>(lo), bits);
            else EMIT(IData, static_cast<IData>(lo), bits);
            break;
        case Form::QUAD: EMIT(QData, static_cast<QData>(q), bits); break;
        case Form::WIDE: EMIT(WData, WDataInP::external(v.words.data()), bits); break;
        default: std::fprintf(stderr, "bad form for v\n"); std::exit(2);
        }
#undef EMIT
    }
}

template <class T, class C>
static void run(const char* out) {
    C c;
    T* const tp = c.spTrace();
    if (!g_timeunit.empty()) c.set_time_unit(g_timeunit);
    if (!g_timeres.empty()) c.set_time_resolution(g_timeres);
    for (auto& dv : g_dumpvars) c.dumpvars(dv.first, dv.second);
    tp->addInitCb(&initCb<T>, nullptr, "top", false, g_sc.codes);
    tp->addFullCb(&dumpCb<T, true>, 0, nullptr);
    tp->addChgCb(&dumpCb<T, false>, 0, nullptr);
    c.open(out);
    for (size_t i = 0; i < g_sc.steps.size(); ++i) {
        const Step& s = g_sc.steps[i];
        if (s.time == ~0ULL) {
            c.flush();
        } else if (s.time == ~1ULL) {
            c.close();
        } else {
            g_stepIdx = i;
            c.dump(s.time);
        }
    }
    c.close();
}

int main(int argc, char** argv) {
    if (argc != 4) {
        std::fprintf(stderr, "usage: driver <scenario> <vcd|fst|saif> <out>\n");
        return 2;
    }
    parse(argv[1]);
    const std::string fmt = argv[2];
    if (fmt == "vcd") run<VerilatedVcd, VerilatedVcdC>(argv[3]);
    else if (fmt == "fst") run<VerilatedFst, VerilatedFstC>(argv[3]);
    else if (fmt == "saif") run<VerilatedSaif, VerilatedSaifC>(argv[3]);
    else return 2;
    return 0;
}
