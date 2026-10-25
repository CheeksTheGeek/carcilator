// Stub: the small VString/cvtToStr subset V3Number uses (bodies copied from V3String.cpp/h).
#pragma once
#include "V3Error.h"
#include <cctype>
template <typename T>
std::string cvtToStr(const T& t) {
    std::ostringstream os;
    os << t;
    return os.str();
}
class VString {
public:
    static string downcase(const string& str) {
        string result = str;
        for (char& cr : result) cr = std::tolower(cr);
        return result;
    }
    static string upcase(const string& str) {
        string result = str;
        for (char& cr : result) cr = std::toupper(cr);
        return result;
    }
    static bool isIdentifierChar(char c) { return isalnum(c) || c == '_'; }
    static bool isIdentifier(const string& str) {
        for (const char c : str)
            if (!isIdentifierChar(c)) return false;
        return true;
    }
};
