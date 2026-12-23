// New windows: which agent caused them, and keeping them away from the human's workspace.
#include "manager.hpp"

#include <csignal>
#include <format>
#include <fstream>
#include <iterator>
#include <sstream>
#include <unistd.h>

#include <hyprland/src/managers/fullscreen/FullscreenController.hpp>

using namespace Offhand;
using namespace Desktop::View;

struct SProcess {
    pid_t    parent = 0;
    uint64_t start  = 0; // clock ticks since boot
};

static std::optional<SProcess> readProcess(pid_t pid) {
    std::ifstream f(std::format("/proc/{}/stat", pid));
    std::string   line;
    if (!std::getline(f, line))
        return std::nullopt;
    const auto CLOSE = line.rfind(')');
    if (CLOSE == std::string::npos)
        return std::nullopt;
    std::stringstream        ss(line.substr(CLOSE + 1));
    std::vector<std::string> fields{std::istream_iterator<std::string>(ss), {}};
    if (fields.size() < 20)
        return std::nullopt;
    return SProcess{static_cast<pid_t>(std::atoi(fields[1].c_str())), std::strtoull(fields[19].c_str(), nullptr, 10)};
}

static bool descendsFrom(pid_t pid, const std::set<pid_t>& roots) {
    if (roots.empty())
        return false;
    for (int depth = 0; pid > 1 && depth < 16; ++depth) {
        if (roots.contains(pid))
            return true;
        const auto P = readProcess(pid);
        if (!P)
            return false;
        pid = P->parent;
    }
    return false;
}

static int64_t processAgeMs(pid_t pid) {
    const auto P = readProcess(pid);
    timespec   ts{};
    clock_gettime(CLOCK_BOOTTIME, &ts);
    return P ? ts.tv_sec * 1000 + ts.tv_nsec / 1000000 - static_cast<int64_t>(P->start * 1000 / sysconf(_SC_CLK_TCK)) : 0;
}

// Programs that ask one that runs already to open a window, whose class can then be anything.
static const std::set<std::string> LAUNCHERS = {
    "dex",         "exo-open", "flatpak",  "gio",      "gtk-launch", "gtk4-launch", "handlr",     "kde-open", "mimeo", "snap",
    "systemd-run", "uwsm",     "uwsm-app", "xdg-open", "alacritty",  "emacsclient", "footclient", "ghostty",  "kitty", "wezterm",
};

// Also inside "cd project && kitty" or "env A=B xdg-open file".
bool CManager::usesLauncher(const std::string& command) {
    for (size_t at = 0; at < command.size();) {
        const size_t END = std::min(command.find_first_of(" \t\n/;|&()\"'", at), command.size());
        if (LAUNCHERS.contains(command.substr(at, END - at)))
            return true;
        at = END + 1;
    }
    return false;
}

// Which agent caused this window? `full`: class and parent are known already.
CAgent* CManager::adopter(const PHLWINDOW& w, bool full) const {
    // The human just used this very program: it is theirs, whoever started it.
    const auto SURF   = w->backend().surface();
    const auto CLIENT = SURF ? SURF->client() : nullptr;
    const bool HUMAN  = CLIENT && m_lastHumanClient == CLIENT && since(std::max(m_lastHumanKey, m_lastHumanPointer)) < 1500;

    const auto PID = w->backend().pid();
    for (auto* A : agents()) {
        std::erase_if(A->m_pids, [](pid_t p) { return kill(p, 0) != 0 && errno == ESRCH; }); // the number may be reused
        if (A->m_ws && !HUMAN && descendsFrom(PID, A->m_pids))
            return A;
    }

    if (full) {
        if (const auto PARENT = w->backend().parent()) {
            if (auto* A = agentForWorkspace(PARENT->m_workspace); A && PARENT != Desktop::focusState()->window())
                return A;
        }
    }

    // A program that runs already opened another window: the one who used it last did it.
    CAgent* best = nullptr;
    for (auto* A : agents()) {
        if (!A->m_ws || HUMAN || since(A->m_lastAction) > 2500 || w->backend().isX11())
            continue;
        if (CLIENT && (A->m_ptr.client == CLIENT || A->m_kb.client == CLIENT) && (!best || A->m_lastAction > best->m_lastAction))
            best = A;
    }
    if (best || !full)
        return best;

    // A single-instance program (terminal servers, browsers) got our start request and opens the
    // window from a process that ran before. A window of a new process is the human's.
    std::string cls = w->backend().metadata().appID;
    std::ranges::transform(cls, cls.begin(), [](unsigned char c) { return std::tolower(c); });
    for (auto* A : agents()) {
        const auto AGO = since(A->m_spawnAt);
        if (!A->m_ws || HUMAN || A->m_spawnStem.empty() || AGO > 15000 || processAgeMs(PID) < AGO)
            continue;
        const auto SHORT = A->m_spawnStem.substr(0, A->m_spawnStem.find('-'));
        // "sh" is part of too many names
        const bool NAMED =
            cls.size() >= 3 && A->m_spawnStem.size() >= 3 && (cls.contains(A->m_spawnStem) || A->m_spawnStem.contains(cls) || (SHORT.size() >= 4 && cls.contains(SHORT)));
        // These say nothing about the window. Take it only if the human did not do anything
        // since then that could have opened it.
        const bool ALONE = A->m_spawnLauncher && std::max(m_lastHumanKey, m_lastHumanPointer) < A->m_spawnAt;
        if (NAMED || (ALONE && AGO < 6000))
            return A;
    }
    return nullptr;
}

void CManager::onWindowCreate(PHLWINDOW w) {
    // Before the map handler runs: keeps a window rule from switching the human's workspace.
    if (adopter(w, false))
        w->m_state |= WINDOW_STATE_NO_INITIAL_FOCUS;
}

void CManager::onWindowOpenEarly(PHLWINDOW w) {
    auto* A = adopter(w, true);
    if (!A)
        return;
    w->m_workspace = A->m_ws;
    w->m_monitor   = A->m_ws->m_monitor;
    w->m_state |= WINDOW_STATE_NO_INITIAL_FOCUS;
    m_adopted.insert(w.get());
    A->m_spawnStem.clear(); // this request is answered
}

void CManager::onWindowOpenLate(PHLWINDOW w) {
    auto* A = agentForWorkspace(w->m_workspace);
    if (A)
        keepQuiet(w, true);
    if (m_adopted.erase(w.get())) {
        // The map handler looked at the human's workspace; a fullscreen window there hides us.
        if (!Fullscreen::controller()->hasFullscreen(w->m_workspace)) {
            w->presentation().alpha(WINDOW_ALPHA_FULLSCREEN)->setValueAndWarp(1.F);
            w->updateFullscreenInputState();
        }
        if (A)
            A->setKbWindow(w);
    }
    if (w->m_workspace) {
        emit(w->m_workspace, "window",
             std::format(" what=open addr=0x{:x} class={} title={}", reinterpret_cast<uintptr_t>(w.get()), encode(w->metadata().appID()),
                         g_pSessionLockManager->isSessionLocked() ? "" : encode(w->metadata().title())));
        dirty(w->m_workspace);
    }
    rescan();
}
