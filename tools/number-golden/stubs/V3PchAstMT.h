// Stub: replaces Verilator's AST precompiled header with the few AST/global
// facilities V3Number.cpp touches.
#pragma once
#include "V3Error.h"
#include "V3Number.h"
#include "V3String.h"
#include "V3File.h"

class FileLine {
public:
    void v3errorEnd(std::ostringstream& s) { V3Error::v3errorEnd(s, "", nullptr); }
    void v3errorEndFatal(std::ostringstream& s) {
        V3Error::v3errorEnd(s, "", nullptr);
        abort();
    }
    static string builtInFilename() { return ""; }
    static FileLine* unusedBuiltIn() {
        static FileLine f;
        return &f;
    }
    FileLine(const string&) {}
    FileLine() {}
};
class AstNode {
public:
    FileLine* fileline() const { return nullptr; }
    AstNode* nextp() const { return nullptr; }
    AstNode* valuep() const { return nullptr; }
    void v3errorEnd(std::ostringstream& s) { V3Error::v3errorEnd(s, "", nullptr); }
};
class AstNodeDType {
public:
    bool isCHandle() const { return false; }
    bool isDouble() const { return false; }
    bool isString() const { return false; }
    int width() const { return 1; }
    bool widthSized() const { return true; }
};
struct AstAtoN {
    enum FmtType : int { ATOI = 10, ATOHEX = 16, ATOOCT = 8, ATOBIN = 2, ATOREAL = -1 };
};
struct V3Options {
    int maxNumWidth() const { return 65536; }
    string xAssign() const { return "unique"; }
    int replicationLimit() const { return 8192; }
};
struct V3Global {
    V3Options opt;
    bool constRemoveXs() const { return false; }
};
inline V3Global v3Global;
struct VIdProtect {
    static string protect(const string& s) { return s; }
};

// Enum display needs real AST; the driver never exercises it, these only satisfy the compiler.
#define VN_AS(x, T) static_cast<const Ast##T*>(x)
class AstEnumItem : public AstNode {
public:
    string prettyName() const { return ""; }
};
class AstEnumDType : public AstNodeDType {
public:
    const AstEnumItem* itemsp() const { return nullptr; }
    bool isSigned() const { return false; }
};
class AstConst : public AstNode {
public:
    const V3Number& num() const { static V3Number n{(AstNode*)nullptr, 1}; return n; }
};
class AstNodeDTypeRef {
public:
    const AstNodeDType* skipRefToEnump() const { return nullptr; }
};
class AstSFormatArg : public AstNode {
public:
    AstNodeDTypeRef* dtypep() const { return nullptr; }
};
