#include "agent.hpp"
#include "keymap.hpp"
#include "manager.hpp"
#include "seat.hpp"

#include <cmath>
#include <format>
#include <numeric>
#include <ranges>

#include <hyprland/src/config/supplementary/executor/Executor.hpp>
#include <hyprland/src/managers/fullscreen/FullscreenController.hpp>
#include <hyprland/src/state/MonitorState.hpp>
#include <hyprland/src/state/workspace/Resolver.hpp>
#include <hyprland/src/state/workspace/State.hpp>

using namespace Hyprmate;
using namespace Desktop::View;

// ---------------------------------------------------------------- life cycle

static const SError LOCKED{"locked", "the session is locked"};

constexpr size_t    MAX_QUEUE = 256, MAX_QUEUED_BYTES = 4 * 1024 * 1024;

CAgent::CAgent(IPeer* peer, std::string name, CHyprColor color) : m_peer(peer), m_name(std::move(name)), m_color(color) {
    m_timer = makeShared<CEventLoopTimer>(
        std::nullopt,
        [this](SP<CEventLoopTimer>, void*) {
            guarded([this] {
                if (!m_waiting)
                    return;
                if (g_pSessionLockManager->isSessionLocked()) {
                    cancelAll(LOCKED);
                    return;
                }
                run([this] { std::exchange(m_waiting, {}).resume(); });
                pump();
            });
        },
        nullptr);
    g_pEventLoopManager->addTimer(m_timer);
}

CAgent::~CAgent() {
    m_peer = nullptr;
    m_queue.clear();
    m_waiting = {};
    m_task.reset();
    release();
    setSelection(nullptr);
    m_timer->cancel();
    g_pEventLoopManager->removeTimer(m_timer);
}

bool CAgent::busy() const {
    return m_task || !m_queue.empty();
}

void CAgent::submit(uint64_t id, const std::string& cmd, Args args) {
    const auto BYTES = [](const Args& a) {
        return std::accumulate(a.begin(), a.end(), size_t{0}, [](size_t n, const auto& kv) { return n + kv.first.size() + kv.second.size(); });
    };
    if (m_queue.size() >= MAX_QUEUE ||
        std::accumulate(m_queue.begin(), m_queue.end(), BYTES(args), [&](size_t n, const auto& j) { return n + BYTES(j.args); }) > MAX_QUEUED_BYTES) {
        m_peer->send(std::format("{} err code=failed msg={}", id, encode("too many commands are waiting")));
        return;
    }
    m_queue.push_back({id, cmd, std::move(args)});
    pump();
}

// Everything that continues a command goes through here. A command can end up in cancelAll()
// itself (an event it causes runs a script of the user that presses stop), and a running
// coroutine cannot be destroyed, so that waits until the command pauses.
void CAgent::run(const std::function<void()>& step) {
    m_running = true;
    step();
    m_running = false;
    if (const auto WHY = std::exchange(m_cancel, std::nullopt))
        cancelAll(*WHY);
}

void CAgent::pump() {
    if (m_pumping)
        return;
    m_pumping = true;
    while (true) {
        if (m_task) {
            if (!m_task.done())
                break;
            finish();
        }
        if (m_queue.empty())
            break;
        m_job = std::move(m_queue.front());
        m_queue.pop_front();
        m_result.clear();
        m_waitedForHuman = false;
        m_lastAction     = Clock::now();
        m_task           = dispatch(m_job);
        run([this] { m_task.start(); });
    }
    m_pumping = false;
}

void CAgent::finish() {
    std::string reply;
    try {
        m_task.rethrow();
        if (m_waitedForHuman)
            m_result += " user=1";
        reply = std::format("{} ok{}", m_job.id, m_result);
    } catch (const SError& e) { reply = std::format("{} err code={} msg={}", m_job.id, e.code, encode(e.msg)); } catch (const std::exception& e) {
        reply = std::format("{} err code=failed msg={}", m_job.id, encode(e.what()));
    }
    m_task.reset();
    // a command that failed half way must not leave anything pressed
    releaseKeys();
    if (m_ownButton)
        unpress(*m_ownButton);
    m_ownButton.reset();
    if (m_peer)
        m_peer->send(reply);
}

void CAgent::cancelAll(const SError& why) {
    if (m_running) {
        m_cancel = why;
        return;
    }
    m_waiting = {};
    m_timer->updateTimeout(std::nullopt);
    const auto FAIL = [&](uint64_t id) {
        if (m_peer)
            m_peer->send(std::format("{} err code={} msg={}", id, why.code, encode(why.msg)));
    };
    if (m_task) {
        m_task.reset();
        FAIL(m_job.id);
    }
    for (const auto& J : std::exchange(m_queue, {}))
        FAIL(J.id);

    releaseKeys();
    m_ownButton.reset();
    if (!m_ptr.buttons.empty()) {
        for (const auto B : std::set<uint32_t>(m_ptr.buttons))
            unpress(B);
        m_ptr.lost = false;
    }
}

void CAgent::release() {
    m_popups.clear();
    releasePointer();
    releaseKeyboard();
    setActiveWindow(nullptr);
    m_kbWin.reset();
    m_kbChosen = false;

    if (m_ws) {
        if (m_humanHere)
            manager->emit(m_ws, "user", " active=0");
        for (const auto& W : Desktop::windowState()->windows()) {
            if (W && W->m_workspace == m_ws)
                manager->keepQuiet(W, false);
        }
        if (g_pHyprRenderer && m_hasPos)
            g_pHyprRenderer->damageBox(cursorDamageBox());
    }
    m_hasPos     = false;
    m_humanHere  = false;
    m_humanUntil = {};
    m_ws.reset();
    m_lastGeometry.clear();
    manager->agentsChanged();
}

// ---------------------------------------------------------------- state

bool CAgent::ownsWindow(const PHLWINDOW& w) const {
    return w && m_ws && w->m_workspace == m_ws && validMapped(w) && !w->isHidden();
}

bool CAgent::workspaceVisible() const {
    return m_ws && m_ws->visible();
}

CBox CAgent::monitorBox() const {
    const auto M = m_ws ? m_ws->m_monitor.lock() : nullptr;
    return M ? CBox{M->m_position, M->m_size} : CBox{};
}

std::optional<std::string> CAgent::geometry(const PHLWORKSPACE& ws) {
    const auto M = ws ? ws->m_monitor.lock() : nullptr;
    if (!M) // also for a moment while monitors are plugged in and out
        return std::nullopt;
    return std::format(" ws={} label={} monitor={} w={} h={} px_w={} px_h={} scale={} transform={} visible={}", encode(ws->addressableName()), encode(ws->displayName()),
                       encode(M->m_name), num(M->m_size.x), num(M->m_size.y), num(M->m_transformedSize.x), num(M->m_transformedSize.y), num(M->m_scale),
                       static_cast<int>(M->m_transform), ws->visible() ? 1 : 0);
}

std::string CAgent::requireGeometry() const {
    if (const auto GEO = geometry(m_ws))
        return *GEO;
    throw SError{"noclaim", m_ws ? "the workspace has no monitor" : "claim a workspace first"};
}

// If the monitor or the workspace moved, the pointer goes with it.
void CAgent::followMonitor() {
    const auto     BOX   = monitorBox();
    const auto     DELTA = BOX.pos() - std::exchange(m_origin, BOX.pos());
    const Vector2D POS{std::clamp(m_pos.x + DELTA.x, BOX.x, BOX.x + BOX.w - 1), std::clamp(m_pos.y + DELTA.y, BOX.y, BOX.y + BOX.h - 1)};
    m_ptr.origin = m_ptr.origin + DELTA;
    if (m_hasPos && POS != m_pos)
        setPos(POS);
}

Vector2D CAgent::toGlobal(const Vector2D& p) const {
    const auto BOX = monitorBox();
    if (BOX.w <= 0)
        throw SError{"noclaim", "the workspace has no monitor"};
    if (p.x < 0 || p.y < 0 || p.x >= BOX.w || p.y >= BOX.h)
        throw SError{"outside", std::format("{},{} is outside {}x{}", num(p.x), num(p.y), num(BOX.w), num(BOX.h))};
    return p + BOX.pos();
}

Vector2D CAgent::argPos(const Args& a) const {
    return toGlobal({argNum(a, "x"), argNum(a, "y")});
}

PHLWINDOW CAgent::argWindow(const Args& a) const {
    const auto ADDR = argStr(a, "win");
    for (const auto& W : Desktop::windowState()->windows()) {
        if (ownsWindow(W) && std::format("0x{:x}", reinterpret_cast<uintptr_t>(W.get())) == ADDR)
            return W;
    }
    throw SError{"nowindow", "no such window on this workspace"};
}

void CAgent::requireReady() const {
    if (!m_ws)
        throw SError{"noclaim", "claim a workspace first"};
    if (manager->m_stopped)
        throw SError{"stopped", "the user stopped all agents"};
    if (g_pSessionLockManager->isSessionLocked())
        throw LOCKED;
}

void CAgent::onHumanActivity() {
    m_humanUntil = Clock::now() + Ms(config.graceMs->value());
    if (!m_humanHere) {
        m_humanHere = true;
        manager->emit(m_ws, "user", " active=1");
        manager->agentsChanged();
        manager->wakeTick();
    }
}

void CAgent::onCommit() {
    m_lastCommit = Clock::now();
}

// Waits while the human works on this very workspace.
Task CAgent::humanClear() {
    requireReady();
    const auto START = Clock::now();
    while (Clock::now() < m_humanUntil) {
        m_waitedForHuman = true;
        if (since(START) > 20000)
            throw SError{"busy", "the user is working on this workspace"};
        co_await sleep(std::max<int64_t>(5, -since(m_humanUntil)));
        requireReady();
    }
    if (m_humanHere) {
        m_humanHere = false;
        manager->emit(m_ws, "user", " active=0");
        manager->agentsChanged();
    }
}

// Is somebody else in the middle of a gesture inside this client?
CAgent::eUser CAgent::userOf(wl_client* client) const {
    if (const auto OTHER = manager->agentOnClient(client, this, false); OTHER && !OTHER->m_ptr.buttons.empty())
        return USER_AGENT;
    // a game that locked the pointer must not lose it either
    if (Seat::humanPointerIn(client) && (g_pInputManager->hasHeldButtons() || g_pInputManager->isConstrained() || (PROTO::data && PROTO::data->dndActive())))
        return USER_HUMAN;
    if (const auto GRAB = g_pSeatManager->m_seatGrab) {
        if (std::ranges::any_of(GRAB->m_surfs, [&](const auto& s) { return s && s->client() == client; }))
            return USER_HUMAN;
    }
    return USER_NOBODY;
}

// Waits until this client is free for a gesture of ours.
Task CAgent::clientFree(wl_client* client) {
    const auto START = Clock::now();
    for (auto user = userOf(client); user != USER_NOBODY; user = userOf(client)) {
        m_waitedForHuman = m_waitedForHuman || user == USER_HUMAN;
        if (since(START) > 5000)
            throw SError{"busy", "this application is being used with another mouse right now"};
        co_await sleep(20);
        requireReady();
    }
}

// ---------------------------------------------------------------- commands

void CAgent::doClaim(const Args& a) {
    const auto SEL    = argStr(a, "ws");
    const auto TARGET = State::Workspace::resolver()->getWorkspaceTargetFromString(SEL);
    if (!TARGET.valid())
        throw SError{"noworkspace", "not a workspace: " + SEL};

    auto ws = State::Workspace::state()->find(TARGET);
    if (!ws) {
        PHLMONITOR mon;
        if (const auto NAME = argStr(a, "monitor", ""); !NAME.empty()) {
            mon = State::monitorState()->query().name(NAME).run();
            if (!mon)
                throw SError{"noworkspace", "no such monitor: " + NAME};
        } else
            mon = Desktop::focusState()->monitor();
        if (!mon)
            throw SError{"noworkspace", "no monitor"};
        ws = State::Workspace::state()->create(TARGET, mon, true);
        if (!ws)
            throw SError{"noworkspace", "cannot create workspace " + SEL};
        ws->ready();
    }
    if (ws != m_ws) {
        if (const auto OTHER = manager->agentForWorkspace(ws))
            throw SError{"claimed", "workspace belongs to agent " + OTHER->m_name};
        if (!ws->m_monitor)
            throw SError{"noworkspace", "the workspace has no monitor"};
        release();
        m_ws     = ws;
        m_origin = monitorBox().pos();
        m_pos    = monitorBox().middle();
        m_hasPos = true;
        for (const auto& W : Desktop::windowState()->windows()) {
            if (ownsWindow(W))
                manager->keepQuiet(W, true);
        }
        manager->rescan();
        manager->startFrames();
        manager->agentsChanged();
    }
    m_lastGeometry = requireGeometry();
    m_result       = m_lastGeometry;
}

void CAgent::doWindows() {
    if (!m_ws)
        throw SError{"noclaim", "claim a workspace first"};
    if (g_pSessionLockManager->isSessionLocked()) // titles can be private
        throw LOCKED;
    const auto             ORIGIN = monitorBox().pos();
    std::vector<PHLWINDOW> list;
    const auto&            ALL = Desktop::windowState()->windows();
    for (const auto& W : ALL | std::views::reverse) {
        if (ownsWindow(W) && W->isFloating())
            list.push_back(W);
    }
    for (const auto& W : ALL | std::views::reverse) {
        if (ownsWindow(W) && !W->isFloating())
            list.push_back(W);
    }
    for (const auto& W : list) {
        const auto BOX = W->geometricBox(IGeometric::GEOMETRIC_GOAL);
        m_peer->send(std::format("{} + addr=0x{:x} class={} title={} x={} y={} w={} h={} floating={} fullscreen={} xwayland={} pid={} focused={}", m_job.id,
                                 reinterpret_cast<uintptr_t>(W.get()), encode(W->metadata().appID()), encode(W->metadata().title()), num(BOX.x - ORIGIN.x), num(BOX.y - ORIGIN.y),
                                 num(BOX.w), num(BOX.h), W->isFloating() ? 1 : 0, Fullscreen::controller()->isFullscreen(W) ? 1 : 0, W->backend().isX11() ? 1 : 0,
                                 W->backend().pid(), m_kbWin == W ? 1 : 0));
    }
}

void CAgent::doSpawn(const Args& a) {
    requireReady();
    const auto CMD = argStr(a, "cmd");
    const auto PID = Config::Supplementary::executor()->spawnRawProc(CMD, m_ws);
    if (!PID || !*PID)
        throw SError{"failed", "cannot start the program"};
    m_pids.insert(static_cast<pid_t>(*PID));

    // Single-instance programs hand the request to a process we did not start. Remember what
    // the window will probably be called.
    std::string stem = CMD.substr(0, CMD.find_first_of(" ;|&"));
    stem             = stem.substr(stem.find_last_of('/') + 1);
    std::ranges::transform(stem, stem.begin(), [](unsigned char c) { return std::tolower(c); });
    m_spawnStem     = stem;
    m_spawnLauncher = CManager::usesLauncher(CMD);
    m_spawnAt       = Clock::now();
    m_result += std::format(" pid={}", *PID);
}

void CAgent::doMark(const Args& a) {
    requireReady();
    const auto POS = argPos(a) - monitorBox().pos(), ROOM = monitorBox().size() - POS;
    SMark      m;
    m.ws     = m_ws;
    m.box    = CBox{POS, Vector2D{std::clamp(argNum(a, "w", 60), 4.0, std::max(4.0, ROOM.x)), std::clamp(argNum(a, "h", 60), 4.0, std::max(4.0, ROOM.y))}};
    m.text   = shorten(argStr(a, "text", ""), 500);
    m.shape  = argStr(a, "shape", "box");
    m.color  = m_color;
    m.until  = Clock::now() + Ms(static_cast<int>(std::clamp(argNum(a, "ms", 4000), 100.0, 60000.0)));
    m.texBox = m.box.copy().expand(400);
    damageMark(m);

    // Every mark is a picture in graphics memory: together at most four times the monitor.
    double area  = m.box.w * m.box.h;
    size_t count = 1;
    for (auto& old : marks | std::views::reverse) {
        if (old.ws != m_ws)
            continue;
        area += old.box.w * old.box.h;
        if (++count > 32 || area > monitorBox().w * monitorBox().h * 4)
            old.until = Clock::now();
    }
    marks.push_back(std::move(m));
    manager->startFrames();
}

Task CAgent::doSettle(const Args& a) {
    if (!m_ws)
        throw SError{"noclaim", "claim a workspace first"};
    const auto QUIET = argNum(a, "quiet", 60), MIN = argNum(a, "min", 40), TIMEOUT = std::clamp(argNum(a, "timeout", 800), 0.0, 60000.0);
    const auto START     = Clock::now();
    const auto ANIMATING = [&] {
        return std::ranges::any_of(Desktop::windowState()->windows(), [&](const auto& w) {
            return ownsWindow(w) && (w->m_realPosition->isBeingAnimated() || w->m_realSize->isBeingAnimated() || w->presentation().alpha(WINDOW_ALPHA_FADE)->isBeingAnimated());
        });
    };
    bool settled = false;
    while (true) {
        const auto WAITED = since(START);
        // the application may not have reacted to the last input yet: never look back past START
        const auto STILL = std::min(since(m_lastCommit), WAITED);
        settled          = WAITED >= MIN && STILL >= QUIET && !ANIMATING();
        if (settled || WAITED >= TIMEOUT)
            break;
        const double NEXT = std::max(MIN - WAITED, QUIET - STILL);
        co_await sleep(static_cast<int>(std::clamp(std::min<double>(NEXT, TIMEOUT - WAITED), 2.0, 50.0)));
        if (!m_ws)
            throw SError{"noclaim", "the workspace is gone"};
    }
    m_result += std::format(" settled={} waited={}", settled ? 1 : 0, since(START));
}

Task CAgent::dispatch(const SJob& job) {
    const auto& C = job.cmd;
    const auto& A = job.args;
    if (C == "claim")
        doClaim(A);
    else if (C == "release")
        release();
    else if (C == "info") {
        const auto POS = m_pos - monitorBox().pos();
        m_result       = requireGeometry() + std::format(" x={} y={} user_here={}", num(POS.x), num(POS.y), Clock::now() < m_humanUntil ? 1 : 0);
    } else if (C == "windows")
        doWindows();
    else if (C == "move")
        co_await hover(argPos(A));
    else if (C == "click")
        co_await doClick(A);
    else if (C == "down" || C == "up")
        co_await doButton(A, C == "down");
    else if (C == "drag")
        co_await doDrag(A);
    else if (C == "scroll")
        co_await doScroll(A);
    else if (C == "type")
        co_await doType(A);
    else if (C == "paste")
        co_await doPaste(A);
    else if (C == "key")
        co_await doKey(A);
    else if (C == "focus")
        co_await doFocus(A);
    else if (C == "spawn")
        doSpawn(A);
    else if (C == "close") {
        requireReady();
        argWindow(A)->sendClose();
    } else if (C == "settle")
        co_await doSettle(A);
    else if (C == "mark")
        doMark(A);
    else
        throw SError{"proto", "unknown command: " + C};
}
