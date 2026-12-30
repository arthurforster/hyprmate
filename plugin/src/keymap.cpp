#include "keymap.hpp"

#include <algorithm>
#include <array>
#include <format>
#include <ranges>
#include <sys/mman.h>
#include <unistd.h>

using namespace Hyprmate;

constexpr uint32_t                          MOD_SHIFT = 1, MOD_CTRL = 4, MOD_ALT = 8, MOD_SUPER = 64, MOD_ALTGR = 128;

const std::vector<CAgentKeymap::SModifier>& CAgentKeymap::modifiers() {
    static const std::vector<SModifier> MODS = {{MOD_CTRL, KEY_LEFTCTRL}, {MOD_ALT, KEY_LEFTALT}, {MOD_SUPER, KEY_LEFTMETA}, {MOD_SHIFT, KEY_LEFTSHIFT}, {MOD_ALTGR, KEY_RIGHTALT}};
    return MODS;
}

// Keys that carry the characters missing in the US layout. Toolkits only look at the symbol, but
// Chromium and Electron drop key codes they have no name for, so these must be keys that exist on
// some real keyboard, and that nobody misses: F13-F24 and the extra keys of Asian keyboards.
constexpr std::array<uint32_t, 26> SPARE_KEYS = {
    KEY_F13,
    KEY_F14,
    KEY_F15,
    KEY_F16,
    KEY_F17,
    KEY_F18,
    KEY_F19,
    KEY_F20,
    KEY_F21,
    KEY_F22,
    KEY_F23,
    KEY_F24,
    KEY_RO,
    KEY_YEN,
    KEY_ZENKAKUHANKAKU,
    KEY_KATAKANA,
    KEY_HIRAGANA,
    KEY_HENKAN,
    KEY_KATAKANAHIRAGANA,
    KEY_MUHENKAN,
    KEY_KPEQUAL,
    KEY_KPCOMMA,
    KEY_HANGEUL,
    KEY_HANJA,
    KEY_KPLEFTPAREN,
    KEY_KPRIGHTPAREN,
};

// Removes "key <NAME> { ... };" from the symbols of a keymap.
static void eraseKey(std::string& keymap, const std::string& name) {
    const auto SYMS = keymap.find("xkb_symbols");
    const auto POS  = SYMS == std::string::npos ? SYMS : keymap.find("key <" + name + ">", SYMS);
    const auto END  = POS == std::string::npos ? POS : keymap.find("};", POS);
    if (END != std::string::npos)
        keymap.erase(POS, END + 2 - POS);
}

std::u32string Hyprmate::utf8to32(const std::string& s) {
    std::u32string out;
    for (size_t i = 0; i < s.size();) {
        const uint8_t C = s[i];
        const int     N = C < 0x80 ? 1 : (C >> 5) == 6 ? 2 : (C >> 4) == 14 ? 3 : (C >> 3) == 30 ? 4 : 0;
        if (!N || i + N > s.size())
            throw SError{"proto", "text is not valid UTF-8"};
        char32_t cp = N == 1 ? C : C & (0xFF >> (N + 1));
        for (int k = 1; k < N; ++k) {
            if ((static_cast<uint8_t>(s[i + k]) & 0xC0) != 0x80)
                throw SError{"proto", "text is not valid UTF-8"};
            cp = (cp << 6) | (static_cast<uint8_t>(s[i + k]) & 0x3F);
        }
        out.push_back(cp);
        i += N;
    }
    return out;
}

CAgentKeymap::CAgentKeymap() {
    auto*          ctx   = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
    xkb_rule_names names = {.rules = "evdev", .model = "pc105", .layout = "us", .variant = "", .options = ""};
    auto*          map   = ctx ? xkb_keymap_new_from_names(ctx, &names, XKB_KEYMAP_COMPILE_NO_FLAGS) : nullptr;
    if (!map) {
        if (ctx)
            xkb_context_unref(ctx);
        throw std::runtime_error("cannot compile the US keymap (is xkeyboard-config installed?)");
    }

    auto* str   = xkb_keymap_get_as_string(map, XKB_KEYMAP_FORMAT_TEXT_V1);
    m_base.text = str;
    free(str);

    for (uint32_t code = 9; code <= 255; ++code) {
        const char* NAME = xkb_keymap_key_get_name(map, code);
        if (!NAME)
            continue;
        if (std::ranges::contains(SPARE_KEYS, code - 8)) {
            m_spare.push_back({.code = code - 8, .name = NAME});
            eraseKey(m_base.text, NAME);
            continue;
        }
        for (uint32_t level = 0; level < std::min(2u, xkb_keymap_num_levels_for_key(map, code, 0)); ++level) {
            const xkb_keysym_t* syms = nullptr;
            if (xkb_keymap_key_get_syms_by_level(map, code, 0, level, &syms) != 1)
                continue;
            const SStroke STROKE{code - 8, level ? MOD_SHIFT : 0};
            m_base.syms.try_emplace(syms[0], STROKE);
            if (const auto CP = xkb_keysym_to_utf32(syms[0]); CP >= 0x20 && CP != 0x7f)
                m_base.chars.try_emplace(CP, STROKE);
        }
    }
    if (m_spare.empty())
        throw std::runtime_error("the keymap has no spare keys");
    m_base.chars[U'\n'] = m_base.chars[U'\r'] = {KEY_ENTER, 0};
    m_base.chars[U'\t']                       = {KEY_TAB, 0};

    xkb_keymap_unref(map);
    xkb_context_unref(ctx);
    publish();
}

CAgentKeymap::~CAgentKeymap() {
    if (m_fd >= 0)
        close(m_fd);
}

void CAgentKeymap::publish() {
    std::string extra;
    for (const auto& K : m_spare) {
        if (K.character)
            extra += std::format("\tkey <{}> {{ [ U{:04X} ] }};\n", K.name, static_cast<uint32_t>(K.character));
    }

    std::string text = m_base.text;
    const auto  SYMS = text.find("xkb_symbols");
    const auto  END  = SYMS == std::string::npos ? SYMS : text.find("\n};", SYMS);
    if (END != std::string::npos)
        text.insert(END + 1, extra);

    // A fresh sealed file every time: clients may still be mapping the old one.
    const int FD = memfd_create("hyprmate-keymap", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    if (FD < 0)
        throw std::runtime_error("memfd_create failed");
    const size_t LEN = text.size() + 1;
    for (size_t off = 0; off < LEN;) {
        const auto N = write(FD, text.c_str() + off, LEN - off);
        if (N <= 0) {
            close(FD);
            throw std::runtime_error("cannot write the keymap");
        }
        off += N;
    }
    fcntl(FD, F_ADD_SEALS, F_SEAL_WRITE | F_SEAL_SHRINK | F_SEAL_GROW);

    if (m_fd >= 0)
        close(m_fd);
    m_fd   = FD;
    m_size = LEN;
    m_tag  = std::format("hyprmate {}", ++m_published);
}

void CAgentKeymap::prepare(std::u32string_view text) {
    // As much of the text as fits into the spare keys at once.
    std::unordered_set<char32_t> needed;
    std::vector<char32_t>        missing;
    for (const auto C : text) {
        const bool SPECIAL = C >= 0x20 && C != 0x7f && !m_base.chars.contains(C);
        if (!SPECIAL || needed.contains(C))
            continue;
        if (needed.size() == m_spare.size())
            break;
        needed.insert(C);
        if (!m_extra.contains(C))
            missing.push_back(C);
    }
    if (missing.empty())
        return;

    for (const auto C : missing) {
        while (needed.contains(m_spare[m_next].character))
            m_next = (m_next + 1) % m_spare.size();
        auto& key = m_spare[m_next];
        m_extra.erase(key.character);
        key.character = C;
        m_extra[C]    = {key.code, 0};
        m_next        = (m_next + 1) % m_spare.size();
    }
    publish();
}

std::optional<CAgentKeymap::SStroke> CAgentKeymap::strokeFor(char32_t c) const {
    if (const auto IT = m_base.chars.find(c); IT != m_base.chars.end())
        return IT->second;
    if (const auto IT = m_extra.find(c); IT != m_extra.end())
        return IT->second;
    return std::nullopt;
}

static std::string lower(std::string s) {
    std::ranges::transform(s, s.begin(), [](unsigned char c) { return std::tolower(c); });
    return s;
}

static std::optional<uint32_t> modByName(const std::string& n) {
    static const std::unordered_map<std::string, uint32_t> NAMES = {
        {"ctrl", MOD_CTRL},   {"control", MOD_CTRL}, {"shift", MOD_SHIFT}, {"alt", MOD_ALT},   {"option", MOD_ALT},
        {"super", MOD_SUPER}, {"meta", MOD_SUPER},   {"win", MOD_SUPER},   {"cmd", MOD_SUPER}, {"altgr", MOD_ALTGR},
    };
    const auto IT = NAMES.find(lower(n));
    return IT == NAMES.end() ? std::nullopt : std::optional{IT->second};
}

static std::vector<std::string> splitPlus(const std::string& s) {
    std::vector<std::string> parts;
    std::string              cur;
    for (size_t i = 0; i < s.size(); ++i) {
        // "ctrl++" means ctrl and the plus key
        if (s[i] == '+' && !cur.empty()) {
            parts.push_back(std::exchange(cur, {}));
            continue;
        }
        cur += s[i];
    }
    if (!cur.empty())
        parts.push_back(cur);
    return parts;
}

uint32_t CAgentKeymap::parseMods(const std::string& mods) {
    uint32_t mask = 0;
    for (const auto& P : splitPlus(mods)) {
        const auto M = modByName(P);
        if (!M)
            throw SError{"nokey", "unknown modifier: " + P};
        mask |= *M;
    }
    return mask;
}

CAgentKeymap::SStroke CAgentKeymap::parseCombo(const std::string& combo) const {
    static const std::unordered_map<std::string, std::string> ALIASES = {
        {"enter", "Return"},   {"esc", "Escape"},       {"del", "Delete"},          {"pgup", "Prior"},     {"pageup", "Prior"},      {"pgdn", "Next"},
        {"pagedown", "Next"},  {"ins", "Insert"},       {"backspace", "BackSpace"}, {"spacebar", "space"}, {"arrowup", "Up"},        {"arrowdown", "Down"},
        {"arrowleft", "Left"}, {"arrowright", "Right"}, {"plus", "plus"},           {"minus", "minus"},    {"printscreen", "Print"}, {"capslock", "Caps_Lock"},
    };

    auto parts = splitPlus(combo);
    if (parts.empty())
        throw SError{"nokey", "empty key"};
    const std::string KEY = parts.back();
    parts.pop_back();

    uint32_t mods = 0;
    for (const auto& P : parts) {
        const auto M = modByName(P);
        if (!M)
            throw SError{"nokey", "unknown modifier: " + P};
        mods |= *M;
    }

    // a lone modifier ("super")
    if (const auto M = modByName(KEY)) {
        for (const auto& MOD : modifiers()) {
            if (MOD.mask == *M)
                return {MOD.code, mods};
        }
    }

    // a single character, layout keys only; "Ctrl+C" means the key and not shift
    if (auto U = utf8to32(KEY); U.size() == 1) {
        if ((mods & (MOD_CTRL | MOD_ALT | MOD_SUPER)) && U[0] >= U'A' && U[0] <= U'Z')
            U[0] += U'a' - U'A';
        if (const auto IT = m_base.chars.find(U[0]); IT != m_base.chars.end())
            return {IT->second.code, IT->second.mods | mods};
    }

    const auto ALIAS = ALIASES.find(lower(KEY));
    const auto SYM   = xkb_keysym_from_name(ALIAS == ALIASES.end() ? KEY.c_str() : ALIAS->second.c_str(), XKB_KEYSYM_CASE_INSENSITIVE);
    const auto IT    = SYM == XKB_KEY_NoSymbol ? m_base.syms.end() : m_base.syms.find(SYM);
    if (IT == m_base.syms.end())
        throw SError{"nokey", "unknown key: " + KEY};
    return {IT->second.code, IT->second.mods | mods};
}
