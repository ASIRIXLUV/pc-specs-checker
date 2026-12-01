#include "specs.hpp"
#include <windows.h>
#include <dxgi.h>
#include <wrl/client.h>
#include <cwchar>
#include <algorithm>
#include <sstream>
#include <iomanip>

namespace {
using std::wstring;
constexpr auto unknown = L"Нет данных";

wstring trim(wstring value) {
    auto first = value.find_first_not_of(L" \t\r\n");
    if (first == wstring::npos) return {};
    return value.substr(first, value.find_last_not_of(L" \t\r\n") - first + 1);
}

wstring registry(const wchar_t* key, const wchar_t* name) {
    DWORD bytes = 0;
    constexpr DWORD flags = RRF_RT_REG_SZ;
    if (RegGetValueW(HKEY_LOCAL_MACHINE, key, name, flags, nullptr, nullptr, &bytes) != ERROR_SUCCESS)
        return {};
    std::vector<wchar_t> text(bytes / sizeof(wchar_t) + 1);
    if (RegGetValueW(HKEY_LOCAL_MACHINE, key, name, flags, nullptr, text.data(), &bytes) != ERROR_SUCCESS)
        return {};
    return trim(text.data());
}

wstring join(const wstring& a, const wstring& b) {
    return a.empty() ? b : b.empty() ? a : a + L"   ·   " + b;
}

wstring capacity(ULONGLONG bytes) {
    constexpr double gib = 1073741824.0;
    bool large = bytes >= 1024 * gib;
    std::wostringstream out;
    out << std::fixed << std::setprecision(1) << bytes / (large ? 1024 * gib : gib);
    auto num = out.str();
    if (num.size() > 2 && num.substr(num.size()-2) == L".0") num.resize(num.size()-2);
    std::replace(num.begin(), num.end(), L'.', L',');
    return num + (large ? L" ТиБ" : L" ГиБ");
}

wstring cores() {
    DWORD bytes = 0;
    GetLogicalProcessorInformationEx(RelationProcessorCore, nullptr, &bytes);
    if (!bytes) return {};
    std::vector<BYTE> buffer(bytes);
    auto data = reinterpret_cast<PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(buffer.data());
    if (!GetLogicalProcessorInformationEx(RelationProcessorCore, data, &bytes)) return {};
    unsigned count = 0;
    for (DWORD i = 0; i < bytes;) {
        data = reinterpret_cast<PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(buffer.data() + i);
        if (!data->Size || data->Size > bytes - i) return {};
        if (data->Relationship == RelationProcessorCore) ++count;
        i += data->Size;
    }
    return count ? L"Ядра: " + std::to_wstring(count) : L"";
}

void graphics(std::vector<Spec>& rows) {
    using Microsoft::WRL::ComPtr;
    ComPtr<IDXGIFactory1> factory;
    const auto start = rows.size();
    if (SUCCEEDED(CreateDXGIFactory1(IID_PPV_ARGS(factory.GetAddressOf())))) {
        for (UINT i = 0; ; ++i) {
            ComPtr<IDXGIAdapter1> adapter;
            if (FAILED(factory->EnumAdapters1(i, adapter.GetAddressOf()))) break;
            DXGI_ADAPTER_DESC1 desc{};
            if (FAILED(adapter->GetDesc1(&desc)) || (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE)) continue;
            wstring detail = desc.DedicatedVideoMemory
                ? L"Выделенная видеопамять: " + capacity(desc.DedicatedVideoMemory) : L"";
            rows.push_back({L"Видеокарта", desc.Description, detail});
        }
    }
    if (start == rows.size()) rows.push_back({L"Видеокарта", unknown, {}});
}

void volumes(std::vector<Spec>& rows) {
    const auto start = rows.size();
    DWORD mask = GetLogicalDrives();
    for (unsigned i = 0; i < 26; ++i) {
        if (!(mask & (1u << i))) continue;
        wchar_t root[] = L"A:\\";
        root[0] += static_cast<wchar_t>(i);
        if (GetDriveTypeW(root) != DRIVE_FIXED) continue;
        wchar_t label[MAX_PATH + 1]{}, fs[64]{};
        GetVolumeInformationW(root, label, MAX_PATH + 1, nullptr, nullptr, nullptr, fs, 64);
        ULARGE_INTEGER total{}, available{};
        wstring space;
        if (GetDiskFreeSpaceExW(root, &available, &total, nullptr))
            space = capacity(total.QuadPart) + L" всего   ·   " + capacity(available.QuadPart) + L" доступно";
        rows.push_back({L"Том", join(wstring(root, 2), label), join(space, fs)});
    }
    if (start == rows.size()) rows.push_back({L"Тома", unknown, {}});
}

wstring boardField(const wchar_t* name) {
    auto value = registry(L"HARDWARE\\DESCRIPTION\\System\\BIOS", name);
    for (auto placeholder : {L"Default string", L"To be filled by O.E.M.", L"Base Board Product Name", L"None"})
        if (_wcsicmp(value.c_str(), placeholder) == 0) return {};
    return value;
}
}

Snapshot inspectComputer() {
    Snapshot s;
    wchar_t host[MAX_COMPUTERNAME_LENGTH + 1]{};
    DWORD length = MAX_COMPUTERNAME_LENGTH + 1;
    s.computer = GetComputerNameW(host, &length) ? host : L"Локальный компьютер";
    auto model = registry(L"HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", L"ProcessorNameString");
    DWORD threads = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    s.rows.push_back({L"Процессор", model.empty() ? unknown : model,
                      join(cores(), threads ? L"Логические процессоры: " + std::to_wstring(threads) : L"")});
    graphics(s.rows);
    MEMORYSTATUSEX mem{};
    mem.dwLength = sizeof(mem);
    bool ok = GlobalMemoryStatusEx(&mem) != FALSE;
    s.rows.push_back({L"Оперативная память", ok ? capacity(mem.ullTotalPhys) : unknown,
                      ok ? capacity(mem.ullAvailPhys) + L" доступно из видимой системе памяти" : L""});
    auto board = boardField(L"BaseBoardProduct");
    auto vendor = boardField(L"BaseBoardManufacturer");
    s.rows.push_back({L"Системная плата", board.empty() ? (vendor.empty() ? unknown : vendor) : board,
                      board.empty() ? L"" : vendor});
    volumes(s.rows);
    constexpr auto osKey = L"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
    auto os = registry(osKey, L"ProductName");
    auto build = registry(osKey, L"CurrentBuildNumber");
    if (os.find(L"Windows 10") == 0 && std::wcstoul(build.c_str(), nullptr, 10) >= 22000)
        os.replace(0, 10, L"Windows 11");
    auto version = registry(osKey, L"DisplayVersion");
    s.rows.push_back({L"Система", os.empty() ? unknown : os, join(version, build.empty() ? L"" : L"Сборка " + build)});
    SYSTEMTIME now{};
    GetLocalTime(&now);
    wchar_t stamp[16]{};
    std::swprintf(stamp, 16, L"%02u:%02u:%02u", unsigned(now.wHour), unsigned(now.wMinute), unsigned(now.wSecond));
    s.time = stamp;
    return s;
}

std::wstring formatReport(const Snapshot& s) {
    std::wstring out = L"PC Specs Checker\r\n" + s.computer + L"  /  " + s.time + L"\r\n";
    for (const auto& row : s.rows) {
        out += L"\r\n" + row.label + L": " + row.value + L"\r\n";
        if (!row.detail.empty()) out += L"  " + row.detail + L"\r\n";
    }
    return out;
}
