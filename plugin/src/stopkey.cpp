#include "stopkey.hpp"

#include <format>
#include <ranges>

using namespace Hyprmate;
using namespace Keybinds;

CStopKey::~CStopKey() {
    remove(); // it calls into the plugin
}

std::string CStopKey::key() const {
    return config.stopKey->value();
}

const char* CStopKey::state() const {
    return m_state;
}

void CStopKey::remove() {
    if (m_bind && mgr() && mgr()->registry().contains(m_bind))
        mgr()->removeBind(m_bind);
    m_bind.reset();
}

void CStopKey::apply() {
    remove();
    m_error.clear();
    m_state            = bind();
    const auto PROBLEM = problem();
    if (!PROBLEM.empty() && PROBLEM != m_reported) // not again whenever the configuration is saved
        HyprlandAPI::addNotification(handle, PROBLEM, CHyprColor(0xffff7a59), 10000);
    m_reported = PROBLEM;
}

const char* CStopKey::bind() {
    const auto               KEY = key();
    std::vector<std::string> names;
    for (const auto& PART : KEY | std::views::split('+')) {
        const std::string_view S(PART.begin(), PART.end());
        const auto             FROM = S.find_first_not_of(" \t");
        names.emplace_back(FROM == S.npos ? "" : S.substr(FROM, S.find_last_not_of(" \t") - FROM + 1));
    }
    if (names.size() <= 1 && KEY.find_first_not_of(" \t") == KEY.npos)
        return "off";
    if (std::ranges::contains(names, "")) {
        m_error = "a key is missing next to a +";
        return "invalid";
    }

    // It has to work whatever the session is doing: locked, in a submap, or while a program grabs all shortcuts.
    constexpr BindFlags FLAGS = BIND_FLAG_LOCKED | BIND_FLAG_DONT_INHIBIT | BIND_FLAG_SUBMAP_UNIVERSAL | BIND_FLAG_ALLOW_INPUT_CAPTURE;
    auto                bind  = CBind::make(std::move(names), FLAGS,
                                            [this] {
                                guarded(m_pressed);
                                return SBindResult{};
                                            },
                                            {.metadata = {.displayKey = KEY, .description = "hyprmate: stop all agents, or let them continue", .handler = "hyprmate", .argument = "toggle"}});
    if (!bind) {
        m_error = bind.error();
        return "invalid";
    }

    bool taken = !mgr()->registry().findByDisplayKey(KEY).empty();
    for (const auto& K : bind->keys()) {
        if (const auto SYM = K.keysym(); SYM && !K.isMod())
            taken = taken || mgr()->findConflictingBind(*SYM, bind->modifierMask());
    }
    if (taken)
        return "taken";

    m_bind = mgr()->addBind(std::move(*bind));
    return "active";
}

std::string CStopKey::problem() const {
    const std::string_view STATE = m_state;
    if (STATE == "taken")
        return std::format("hyprmate: {} is used in your own configuration, so hyprmate leaves it alone. `hyprmate doctor` says more.", key());
    if (STATE == "invalid")
        return std::format("hyprmate: there is no stop key, plugin:hyprmate:stop_key = \"{}\" is not valid: {}", key(), m_error);
    return "";
}
