// Stub: V3OutFormatter::quoteNameControls (LA_C branch) copied from V3File.cpp:928-974.
#pragma once
#include "V3String.h"
class V3OutFormatter {
public:
    enum Language : uint8_t { LA_C, LA_JSON, LA_MK, LA_VERILOG, LA_XML };
    static string quoteNameControls(const string& namein, Language = LA_C) {
        string out;
        for (const char c : namein) {
            if (c == '\\' || c == '"') {
                out += "\\"s + c;
            } else if (c == '\n') {
                out += "\\n";
            } else if (c == '\r') {
                out += "\\r";
            } else if (c == '\t') {
                out += "\\t";
            } else if (std::isprint(c)) {
                out += c;
            } else {
                const string octal
                    = "\\"s + cvtToStr((c >> 6) & 3) + cvtToStr((c >> 3) & 7) + cvtToStr(c & 7);
                out += octal;
            }
        }
        return out;
    }
};
