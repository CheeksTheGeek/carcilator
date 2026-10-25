// Stub of V3Global.h for the graph-golden driver: just the option and debug hooks V3Graph* touch.
#pragma once
#include "V3Error.h"
#include "V3Hash.h"
struct V3Options {
    bool m_fAcycSimp = true;  // the driver flips this per test case
    bool fAcycSimp() const { return m_fAcycSimp; }
    bool debugNondeterminism() const { return false; }
};
struct V3Global {
    V3Options opt;
    string debugFilename(const string& nameComment) const { return nameComment; }
};
inline V3Global v3Global;
inline int dumpGraphLevel() { return 0; }
template <class T>
inline string cvtToHex(const T) { return ""; }
template <class T>
inline string cvtToStr(const T&) { return ""; }
#define v3fatal(msg) v3error(msg)
#include <iostream>
using std::cout;
