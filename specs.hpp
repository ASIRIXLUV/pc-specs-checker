#pragma once
#include <string>
#include <vector>

struct Spec {
    std::wstring label;
    std::wstring value;
    std::wstring detail;
};

struct Snapshot {
    std::wstring computer;
    std::wstring time;
    std::vector<Spec> rows;
};

Snapshot inspectComputer();
std::wstring formatReport(const Snapshot& snapshot);
