#pragma once

#include "common.hpp"

// The text format of the control protocol, see docs/protocol.md.
namespace Hyprmate {
    using Args = std::map<std::string, std::string>;

    std::string encode(const std::string& s);
    std::string decode(const std::string& s); // throws SError
    std::string num(double v);
    // at most this many bytes, without cutting a character in half
    std::string shorten(const std::string& s, size_t bytes);

    // An argument without default is required. Both throw SError.
    double      argNum(const Args& a, const std::string& k, std::optional<double> def = std::nullopt);
    std::string argStr(const Args& a, const std::string& k, std::optional<std::string> def = std::nullopt);
}
