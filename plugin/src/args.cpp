#include "args.hpp"

#include <charconv>
#include <cmath>
#include <format>

using namespace Hyprmate;

std::string Hyprmate::encode(const std::string& s) {
    std::string out;
    out.reserve(s.size());
    for (const unsigned char C : s) {
        if (std::isalnum(C) || C == '-' || C == '_' || C == '.' || C == '~' || C == '/' || C == ':' || C == ',')
            out += static_cast<char>(C);
        else
            out += std::format("%{:02X}", C);
    }
    return out;
}

std::string Hyprmate::num(double v) {
    auto s = std::format("{:.2f}", v);
    while (s.back() == '0')
        s.pop_back();
    if (s.back() == '.')
        s.pop_back();
    return s == "-0" ? "0" : s;
}

std::string Hyprmate::decode(const std::string& s) {
    std::string out;
    out.reserve(s.size());
    for (size_t i = 0; i < s.size(); ++i) {
        if (s[i] != '%') {
            out += s[i];
            continue;
        }
        const auto HEX = [](char c) { return c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1; };
        if (i + 2 >= s.size() || HEX(s[i + 1]) < 0 || HEX(s[i + 2]) < 0)
            throw SError{"proto", "bad percent encoding"};
        out += static_cast<char>(HEX(s[i + 1]) * 16 + HEX(s[i + 2]));
        i += 2;
    }
    return out;
}

std::string Hyprmate::shorten(const std::string& s, size_t bytes) {
    if (s.size() <= bytes)
        return s;
    while (bytes > 0 && (static_cast<unsigned char>(s[bytes]) & 0xc0) == 0x80)
        --bytes;
    return s.substr(0, bytes);
}

double Hyprmate::argNum(const Args& a, const std::string& k, std::optional<double> def) {
    const auto IT = a.find(k);
    if (IT == a.end()) {
        if (def)
            return *def;
        throw SError{"proto", "missing argument: " + k};
    }
    double v             = 0;
    const auto [ptr, ec] = std::from_chars(IT->second.data(), IT->second.data() + IT->second.size(), v);
    if (ec != std::errc{} || ptr != IT->second.data() + IT->second.size() || !std::isfinite(v))
        throw SError{"proto", "not a number: " + k};
    return v;
}

std::string Hyprmate::argStr(const Args& a, const std::string& k, std::optional<std::string> def) {
    const auto IT = a.find(k);
    if (IT != a.end())
        return IT->second;
    if (!def)
        throw SError{"proto", "missing argument: " + k};
    return *def;
}
