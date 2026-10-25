// Golden driver: links the UNMODIFIED Verilator V3Number.cpp (copied to ref/) against
// small stubs (stubs/) and evaluates one operation per stdin line.
//
// Input line : op<TAB>a<TAB>b          (b may hold several operands joined by '|')
// Output line: op<TAB>a<TAB>b<TAB>result_ascii   (result is "ERR" if V3Number raised v3error)
//
// Operand syntax:  W'[s]b..., W'[s]h..., etc. (V3Number::create)  |  r:<double>  |  s:<string>
#include "V3PchAstMT.h"

#include <cmath>
#include <iostream>
#include <map>
#include <functional>

static FileLine g_fl;
static int g_errors = 0;  // incremented by stubs/V3Error.h for EC_ERROR

using N = V3Number;
static N mk(int w) { return N((AstNode*)nullptr, w); }

static N parse_operand(const string& t) {
    if (t.rfind("r:", 0) == 0) return N((AstNode*)nullptr, N::Double(), std::stod(t.substr(2)));
    if (t.rfind("s:", 0) == 0) return N((AstNode*)nullptr, N::String(), t.substr(2));
    return N((AstNode*)nullptr, N::VerilogNumberLiteral(), t.c_str());
}

static std::vector<string> split(const string& s, char c) {
    std::vector<string> out;
    string cur;
    for (char ch : s) {
        if (ch == c) {
            out.push_back(cur);
            cur.clear();
        } else {
            cur += ch;
        }
    }
    out.push_back(cur);
    return out;
}

using Fn = std::function<string(const N&, const std::vector<string>&)>;

static string asc(const N& n) { return n.ascii(); }

#define BIN(NAME, METHOD, OUTW) \
    {NAME, [](const N& a, const std::vector<string>& b) { \
         N r = mk(OUTW); \
         N bb = parse_operand(b.at(0)); \
         r.METHOD(a, bb); \
         return asc(r); \
     }}
#define UN(NAME, METHOD, OUTW) \
    {NAME, [](const N& a, const std::vector<string>&) { \
         N r = mk(OUTW); \
         r.METHOD(a); \
         return asc(r); \
     }}

int main() {
    std::map<string, Fn> ops = {
        BIN("add", opAdd, a.width()),
        BIN("sub", opSub, a.width()),
        BIN("mul", opMul, a.width()),
        BIN("mul_s", opMulS, a.width()),
        BIN("div", opDiv, a.width()),
        BIN("div_s", opDivS, a.width()),
        BIN("mod_div", opModDiv, a.width()),
        BIN("mod_div_s", opModDivS, a.width()),
        BIN("and", opAnd, a.width()),
        BIN("or", opOr, a.width()),
        BIN("xor", opXor, a.width()),
        BIN("shift_l", opShiftL, a.width()),
        BIN("shift_r", opShiftR, a.width()),
        BIN("pow_uu", opPow, a.width()),
        BIN("pow_su", opPowSU, a.width()),
        BIN("pow_ss", opPowSS, a.width()),
        BIN("pow_us", opPowUS, a.width()),
        BIN("eq", opEq, 1),
        BIN("neq", opNeq, 1),
        BIN("case_eq", opCaseEq, 1),
        BIN("case_neq", opCaseNeq, 1),
        BIN("wild_eq", opWildEq, 1),
        BIN("wild_neq", opWildNeq, 1),
        BIN("lt", opLt, 1),
        BIN("lt_s", opLtS, 1),
        BIN("lte", opLte, 1),
        BIN("lte_s", opLteS, 1),
        BIN("gt", opGt, 1),
        BIN("gt_s", opGtS, 1),
        BIN("gte", opGte, 1),
        BIN("gte_s", opGteS, 1),
        BIN("log_and", opLogAnd, 1),
        BIN("log_or", opLogOr, 1),
        BIN("log_eq", opLogEq, 1),
        BIN("log_if", opLogIf, 1),
        BIN("buf_if1", opBufIf1, a.width()),
        BIN("concat", opConcat, a.width() + parse_operand(b[0]).width()),
        UN("not", opNot, a.width()),
        UN("negate", opNegate, a.width()),
        UN("red_and", opRedAnd, 1),
        UN("red_or", opRedOr, 1),
        UN("red_xor", opRedXor, 1),
        UN("log_not", opLogNot, 1),
        UN("is_unknown", opIsUnknown, 1),
        UN("one_hot", opOneHot, 1),
        UN("one_hot0", opOneHot0, 1),
        UN("count_ones", opCountOnes, 32),
        UN("clog2", opCLog2, 32),
        UN("most_set_bit_p1", opMostSetBitP1, 32),
        UN("bits_non_xz", opBitsNonXZ, a.width()),
        UN("bits_one", opBitsOne, a.width()),
        UN("bits_xz", opBitsXZ, a.width()),
        UN("bits_z", opBitsZ, a.width()),
        UN("assign_same", opAssign, a.width()),
        UN("assign_non_xz", opAssignNonXZ, a.width()),
    };
    // Ops with non-uniform argument shapes.
    ops["shift_rs"] = [](const N& a, const std::vector<string>& b) {
        N r = mk(a.width());
        r.opShiftRS(a, parse_operand(b.at(0)), a.width());
        return asc(r);
    };
    ops["extend_s"] = [](const N& a, const std::vector<string>& b) {
        N r = mk(std::stoi(b.at(0)));
        r.opExtendS(a, a.width());
        return asc(r);
    };
    ops["extend_xz"] = [](const N& a, const std::vector<string>& b) {
        N r = mk(std::stoi(b.at(0)));
        r.opExtendXZ(a, a.width());
        return asc(r);
    };
    ops["assign_w"] = [](const N& a, const std::vector<string>& b) {
        N r = mk(std::stoi(b.at(0)));
        r.opAssign(a);
        return asc(r);
    };
    ops["sel"] = [](const N& a, const std::vector<string>& b) {
        auto p = split(b.at(0), ':');
        const uint32_t msb = std::stoul(p.at(0)), lsb = std::stoul(p.at(1));
        N r = mk(msb - lsb + 1);
        r.opSel(a, msb, lsb);
        return asc(r);
    };
    ops["repl"] = [](const N& a, const std::vector<string>& b) {
        const uint32_t n = std::stoul(b.at(0));
        N r = mk(a.width() * n);
        r.opRepl(a, n);
        return asc(r);
    };
    ops["clean"] = [](const N& a, const std::vector<string>& b) {
        const uint32_t w = std::stoul(b.at(0));
        N r = mk(w);
        r.opClean(a, w);
        return asc(r);
    };
    ops["sel_into"] = [](const N& a, const std::vector<string>& b) {
        // b = "<dest-width>:<lsb>:<width>"; dest starts zero
        auto p = split(b.at(0), ':');
        N r = mk(std::stoi(p.at(0)));
        r.opSelInto(a, std::stoi(p.at(1)), std::stoi(p.at(2)));
        return asc(r);
    };
    ops["count_bits"] = [](const N& a, const std::vector<string>& b) {
        N r = mk(32);
        r.opCountBits(a, parse_operand(b.at(0)), parse_operand(b.at(1)), parse_operand(b.at(2)));
        return asc(r);
    };
    ops["stream_l"] = [](const N& a, const std::vector<string>& b) {
        N r = mk(a.width());
        r.opStreamL(a, parse_operand(b.at(0)));
        return asc(r);
    };
    ops["set_range"] = [](const N& a, const std::vector<string>& b) {
        // a = starting value; b = "<lsb>:<width>:<bitchar>"
        auto p = split(b.at(0), ':');
        N r = mk(a.width());
        r.opAssign(a);
        r.opSetRange(std::stoul(p.at(0)), std::stoul(p.at(1)), p.at(2).at(0));
        return asc(r);
    };
    // Predicates / accessors (one scalar per row)
    auto pred = [&](const char* name, std::function<string(const N&, const std::vector<string>&)> f) {
        ops[name] = f;
    };
    pred("ascii", [](const N& a, auto&) { return asc(a); });
    pred("ascii_bare", [](const N& a, auto&) { return a.ascii(false, true); });
    pred("width_to_fit", [](const N& a, auto&) { return std::to_string(a.widthToFit()); });
    pred("count_ones_m", [](const N& a, auto&) { return std::to_string(a.countOnes()); });
    pred("most_set_bit_p1_m", [](const N& a, auto&) { return std::to_string(a.mostSetBitP1()); });
    pred("least_set_bit_p1", [](const N& a, auto&) { return std::to_string(a.leastSetBitP1()); });
    pred("is_all_z", [](const N& a, auto&) { return std::to_string(a.isAllZ()); });
    pred("is_all_x", [](const N& a, auto&) { return std::to_string(a.isAllX()); });
    pred("is_eq_zero", [](const N& a, auto&) { return std::to_string(a.isEqZero()); });
    pred("is_neq_zero", [](const N& a, auto&) { return std::to_string(a.isNeqZero()); });
    pred("is_eq_one", [](const N& a, auto&) { return std::to_string(a.isEqOne()); });
    pred("is_eq_all_ones", [](const N& a, auto&) { return std::to_string(a.isEqAllOnes()); });
    pred("is_four_state", [](const N& a, auto&) { return std::to_string(a.isFourState()); });
    pred("is_any_x", [](const N& a, auto&) { return std::to_string(a.isAnyX()); });
    pred("is_any_xz", [](const N& a, auto&) { return std::to_string(a.isAnyXZ()); });
    pred("is_any_z", [](const N& a, auto&) { return std::to_string(a.isAnyZ()); });
    pred("is_negative", [](const N& a, auto&) { return std::to_string(a.isNegative()); });
    pred("has_z", [](const N& a, auto&) { return std::to_string(a.hasZ()); });
    pred("fits_in_uint", [](const N& a, auto&) { return std::to_string(a.fitsInUInt()); });
    pred("is_case_eq", [](const N& a, auto& b) {
        return std::to_string(a.isCaseEq(parse_operand(b.at(0))));
    });
    pred("is_lt_xz", [](const N& a, auto& b) {
        return std::to_string(a.isLtXZ(parse_operand(b.at(0))));
    });
    pred("to_uint", [](const N& a, auto&) { return std::to_string(a.toUInt()); });
    pred("to_sint", [](const N& a, auto&) { return std::to_string(a.toSInt()); });
    pred("to_uquad", [](const N& a, auto&) { return std::to_string(a.toUQuad()); });
    pred("to_squad", [](const N& a, auto&) { return std::to_string(a.toSQuad()); });
    pred("to_string", [](const N& a, auto&) { return "\"" + a.toString() + "\""; });
    pred("to_decimal_s", [](const N& a, auto&) { return a.toDecimalS(); });
    pred("to_decimal_u", [](const N& a, auto&) { return a.toDecimalU(); });
    pred("to_real_string", [](const N& a, auto&) { return a.toRealString(); });
    pred("to_double", [](const N& a, auto&) { return asc(N((AstNode*)nullptr, N::Double(), a.toDouble())); });
    pred("edata_word", [](const N& a, auto& b) { return std::to_string(a.edataWord(std::stoi(b.at(0)))); });
    pred("data_byte", [](const N& a, auto& b) { return std::to_string(a.dataByte(std::stoi(b.at(0)))); });
    pred("emit_c", [](const N& a, auto&) { return a.emitC(); });
    pred("bit_is0", [](const N& a, auto& b) { return std::to_string(a.bitIs0(std::stoi(b.at(0)))); });
    pred("bit_is1", [](const N& a, auto& b) { return std::to_string(a.bitIs1(std::stoi(b.at(0)))); });
    pred("bit_is_x", [](const N& a, auto& b) { return std::to_string(a.bitIsX(std::stoi(b.at(0)))); });
    pred("bit_is_z", [](const N& a, auto& b) { return std::to_string(a.bitIsZ(std::stoi(b.at(0)))); });
    pred("bit_is_xz", [](const N& a, auto& b) { return std::to_string(a.bitIsXZ(std::stoi(b.at(0)))); });
    pred("bit_is1_extend", [](const N& a, auto& b) { return std::to_string(a.bitIs1Extend(std::stoi(b.at(0)))); });
    pred("is_bits_zero", [](const N& a, auto& b) {
        auto p = split(b.at(0), ':');
        return std::to_string(a.isBitsZero(std::stoi(p.at(0)), std::stoi(p.at(1))));
    });
    // $display-style formatting; b = vformat, e.g. %0h; signedness follows the operand.
    pred("fmt", [](const N& a, auto& b) {
        return a.displayed(&g_fl, b.at(0), a.isSigned() ? VFormatAttr::SIGNED : VFormatAttr::UNSIGNED);
    });
    // Double ops
    ops["i_to_rd"] = [](const N& a, auto&) { N r = mk(64); r.opIToRD(a, false); return asc(r); };
    ops["is_to_rd"] = [](const N& a, auto&) { N r = mk(64); r.opISToRD(a); return asc(r); };
    ops["r_to_is32"] = [](const N& a, auto&) { N r = mk(32); r.opRToIS(a); return asc(r); };
    ops["r_to_is64"] = [](const N& a, auto&) { N r = mk(64); r.opRToIS(a); return asc(r); };
    ops["r_to_i_round_s32"] = [](const N& a, auto&) { N r = mk(32); r.opRToIRoundS(a); return asc(r); };
    ops["r_to_i_round_s64"] = [](const N& a, auto&) { N r = mk(64); r.opRToIRoundS(a); return asc(r); };
    ops["real_to_bits"] = [](const N& a, auto&) { N r = mk(64); r.opRealToBits(a); return asc(r); };
    ops["bits_to_real_d"] = [](const N& a, auto&) { N r = mk(64); r.opBitsToRealD(a); return asc(r); };
    ops["negate_d"] = [](const N& a, auto&) { N r = mk(64); r.opNegateD(a); return asc(r); };
#define DOP(NAME, METHOD, W) \
    ops[NAME] = [](const N& a, const std::vector<string>& b) { \
        N r = mk(W); \
        r.METHOD(a, parse_operand(b.at(0))); \
        return asc(r); \
    }
    DOP("add_d", opAddD, 64);
    DOP("sub_d", opSubD, 64);
    DOP("mul_d", opMulD, 64);
    DOP("div_d", opDivD, 64);
    DOP("pow_d", opPowD, 64);
    DOP("eq_d", opEqD, 1);
    DOP("neq_d", opNeqD, 1);
    DOP("gt_d", opGtD, 1);
    DOP("gte_d", opGteD, 1);
    DOP("lt_d", opLtD, 1);
    DOP("lte_d", opLteD, 1);
    // String ops
    ops["len_n"] = [](const N& a, auto&) { N r = mk(32); r.opLenN(a); return asc(r); };
    ops["to_lower_n"] = [](const N& a, auto&) { N r = N((AstNode*)nullptr, N::String(), ""); r.opToLowerN(a); return asc(r); };
    ops["to_upper_n"] = [](const N& a, auto&) { N r = N((AstNode*)nullptr, N::String(), ""); r.opToUpperN(a); return asc(r); };
    ops["concat_n"] = [](const N& a, const std::vector<string>& b) {
        N r = N((AstNode*)nullptr, N::String(), "");
        r.opConcatN(a, parse_operand(b.at(0)));
        return asc(r);
    };
    ops["repl_n"] = [](const N& a, const std::vector<string>& b) {
        N r = N((AstNode*)nullptr, N::String(), "");
        r.opReplN(a, (uint32_t)std::stoul(b.at(0)));
        return asc(r);
    };
    ops["substr_n"] = [](const N& a, const std::vector<string>& b) {
        N r = N((AstNode*)nullptr, N::String(), "");
        r.opSubstrN(a, parse_operand(b.at(0)), parse_operand(b.at(1)));
        return asc(r);
    };
    ops["getc_n"] = [](const N& a, const std::vector<string>& b) {
        N r = mk(8);
        r.opGetcN(a, parse_operand(b.at(0)));
        return asc(r);
    };
    ops["putc_n"] = [](const N& a, const std::vector<string>& b) {
        N r = N((AstNode*)nullptr, N::String(), "");
        r.opPutcN(a, parse_operand(b.at(0)), parse_operand(b.at(1)));
        return asc(r);
    };
    ops["compare_nn"] = [](const N& a, const std::vector<string>& b) {
        N r = mk(32);
        r.opCompareNN(a, parse_operand(b.at(0)), std::stoi(b.at(1)) != 0);
        return asc(r);
    };
#define SOP(NAME, METHOD) \
    ops[NAME] = [](const N& a, const std::vector<string>& b) { \
        N r = mk(1); \
        r.METHOD(a, parse_operand(b.at(0))); \
        return asc(r); \
    }
    SOP("eq_n", opEqN);
    SOP("neq_n", opNeqN);
    SOP("gt_n", opGtN);
    SOP("gte_n", opGteN);
    SOP("lt_n", opLtN);
    SOP("lte_n", opLteN);
    ops["atoi_n10"] = [](const N& a, auto&) { N r = mk(32); r.opAtoN(a, 10); return asc(r); };
    ops["atoi_n16"] = [](const N& a, auto&) { N r = mk(32); r.opAtoN(a, 16); return asc(r); };
    ops["atoi_n8"] = [](const N& a, auto&) { N r = mk(32); r.opAtoN(a, 8); return asc(r); };
    ops["atoi_n2"] = [](const N& a, auto&) { N r = mk(32); r.opAtoN(a, 2); return asc(r); };
    ops["atoreal_n"] = [](const N& a, auto&) { N r = mk(64); r.opAtoN(a, AstAtoN::ATOREAL); return asc(r); };
    ops["n_to_i"] = [](const N& a, auto&) { N r = mk(a.width()); r.opNToI(a); return asc(r); };
    ops["cvt_pack_string"] = [](const N& a, auto&) {
        N r = N((AstNode*)nullptr, N::String(), "");
        r.opCvtPackString(a);
        return asc(r);
    };
    // parse: a is raw literal text, result is ascii() or ERR
    ops["parse"] = nullptr;

    string line;
    while (std::getline(std::cin, line)) {
        if (line.empty() || line[0] == '#') continue;
        auto cols = split(line, '\t');
        const string op = cols.at(0);
        const string a = cols.size() > 1 ? cols[1] : "";
        const string b = cols.size() > 2 ? cols[2] : "";
        GoldenLog::errors() = 0;
        string res;
        if (op == "parse") {
            N n = parse_operand(a);
            res = GoldenLog::errors() ? "ERR" : asc(n);
        } else {
            auto it = ops.find(op);
            if (it == ops.end() || !it->second) {
                std::cerr << "unknown op " << op << "\n";
                return 2;
            }
            N an = parse_operand(a);
            if (GoldenLog::errors()) {
                res = "ERR";
            } else {
                res = it->second(an, split(b, '|'));
                if (GoldenLog::errors()) res = "ERR";
            }
        }
        // Escape bytes outside printable ASCII as \xHH so rows stay one TSV line of ASCII.
        string esc;
        for (unsigned char c : res) {
            if (c < 0x20 || c >= 0x7f) {
                char buf[8];
                snprintf(buf, sizeof buf, "\\x%02x", c);
                esc += buf;
            } else {
                esc += static_cast<char>(c);
            }
        }
        std::cout << op << '\t' << a << '\t' << b << '\t' << esc << '\n';
    }
    (void)g_errors;
    return 0;
}
