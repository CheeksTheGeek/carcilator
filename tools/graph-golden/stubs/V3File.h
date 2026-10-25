// Stub of V3File.h: only V3Graph::dumpDotFile (never called by the driver) uses it.
#pragma once
#include <fstream>
#include <memory>
#include <string>
struct V3File {
    static std::ofstream* new_ofstream(const std::string& f) { return new std::ofstream{f}; }
};
