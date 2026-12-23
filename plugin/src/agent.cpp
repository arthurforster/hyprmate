#include "agent.hpp"
#include "keymap.hpp"
#include "manager.hpp"
#include "seat.hpp"

#include <charconv>
#include <cmath>
#include <format>
#include <ranges>
#include <sstream>

#include <hyprland/src/config/supplementary/executor/Executor.hpp>
#include <hyprland/src/managers/fullscreen/FullscreenController.hpp>
#include <hyprland/src/state/MonitorState.hpp>
#include <hyprland/src/state/workspace/Resolver.hpp>
#include <hyprland/src/state/workspace/State.hpp>

using namespace Offhand;
using namespace Desktop::View;

// ---------------------------------------------------------------- helpers

std::string Offhand::encode(const std::string& s) {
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

std::string Offhand::num(double v) {
    auto s = std::format("{:.2f}", v);
    while (s.back() == '0')
        s.pop_back();
    if (s.back() == '.')
        s.pop_back();
    return s == "-0" ? "0" : s;
}

double CAgent::argNum(const Args& a, const std::string& k, std::optional<double> def) const {
    const auto IT = a.find(k);
    if (IT == a.end()) {
        if (def)
            return *def;
        throw SError{"proto", "missing argument: " + k};
    }
    double     v         = 0;
    const auto [ptr, ec] = std::from_chars(IT->second.data(), IT->second.data() + IT->second.size(), v);
    if (ec != std::errc{} || ptr != IT->second.data() + IT->second.size() || !std::isfinite(v))
        throw SError{"proto", "not a number: " + k};
    return v;
}

static std::string argStr(const Args& a, const std::string& k, std::optional<std::string> def = std::nullopt) {
    const auto IT = a.find(k);
    if (IT != a.end())
        return IT->second;
    if (!def)
        throw SError{"proto", "missing argument: " + k};
    return *def;
}

static uint32_t argButton(const Args& a) {
    static const std::unordered_map<std::string, uint32_t> BUTTONS = {
        {"left", BTN_LEFT}, {"right", BTN_RIGHT}, {"middle", BTN_MIDDLE}, {"back", BTN_SIDE}, {"forward", BTN_EXTRA}};
    const auto IT = BUTTONS.find(argStr(a, "button", "left"));
    if (IT == BUTTONS.end())
        throw SError{"proto", "unknown button"};
    return IT->second;
}

static uint32_t argMods(const Args& a) {
    return CAgentKeymap::parseMods(argStr(a, "mods", ""));
}

static bool sameClientSurface(const WP<CWLSurfaceResource>& s, wl_client* c) {
    return s && s->client() == c;
}

static bool humanPointerIn(wl_client* c) {
    return c && sameClientSurface(g_pSeatManager->m_state.pointerFocus, c);
}

static bool humanKeyboardIn(wl_client* c) {
    return c && sameClientSurface(g_pSeatManager->m_state.keyboardFocus, c);
}

// ---------------------------------------------------------------- life cycle

CAgent::CAgent(IPeer* peer, std::string name, CHyprColor color) : m_peer(peer), m_name(std::move(name)), m_color(color) {
    m_timer = makeShared<CEventLoopTimer>(
        std::nullopt,
        [this](SP<CEventLoopTimer>, void*) {
            if (!m_waiting)
                return;
            std::exchange(m_waiting, {}).resume();
            pump();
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
    m_timer->cancel();
    g_pEventLoopManager->removeTimer(m_timer);
}

bool CAgent::busy() const {
    return m_task || !m_queue.empty();
}

void CAgent::submit(uint64_t id, const std::string& cmd, Args args) {
    m_queue.push_back({id, cmd, std::move(args)});
    pump();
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
        m_task.start();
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
    } catch (const SError& e) {
        reply = std::format("{} err code={} msg={}", m_job.id, e.code, encode(e.msg));
    } catch (const std::exception& e) { reply = std::format("{} err code=failed msg={}", m_job.id, encode(e.what())); }
    m_task.reset();
    if (m_peer)
        m_peer->send(reply);
}

void CAgent::cancelAll(const SError& why) {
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

    if (m_mods && m_kb.client)
        changeMods(m_mods, 0);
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

    if (m_ws) {
        for (const auto& W : Desktop::windowState()->windows()) {
            if (W && W->m_workspace == m_ws)
                W->m_requestSuppression.activateFocusOnly = false;
        }
        if (g_pHyprRenderer && m_hasPos)
            g_pHyprRenderer->damageBox(cursorDamageBox());
    }
    m_hasPos = false;
    m_ws.reset();
    m_lastGeometry.clear();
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

std::string CAgent::geometry() const {
    const auto M = m_ws ? m_ws->m_monitor.lock() : nullptr;
    if (!M)
        throw SError{"noclaim", "claim a workspace first"};
    return std::format(" ws={} label={} monitor={} w={} h={} px_w={} px_h={} scale={} transform={} visible={}", encode(m_ws->addressableName()), encode(m_ws->displayName()),
                       encode(M->m_name), num(M->m_size.x), num(M->m_size.y), num(M->m_transformedSize.x), num(M->m_transformedSize.y), num(M->m_scale),
                       static_cast<int>(M->m_transform), workspaceVisible() ? 1 : 0);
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
        throw SError{"locked", "the session is locked"};
}

void CAgent::onHumanActivity() {
    m_humanUntil = Clock::now() + Ms(config.graceMs->value());
    if (!m_humanHere) {
        m_humanHere = true;
        if (m_peer)
            manager->emit(m_ws, "user", " active=1");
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
    }
}

// Waits until nobody is in the middle of a gesture inside this client.
Task CAgent::clientFree(wl_client* client) {
    const auto START = Clock::now();
    while (true) {
        const auto OTHER     = manager->agentOnClient(client, this, false);
        const bool AGENTDRAG = OTHER && !OTHER->m_ptr.buttons.empty();
        const bool HUMANDRAG = humanPointerIn(client) && (g_pInputManager->hasHeldButtons() || (PROTO::data && PROTO::data->dndActive()));
        bool       grab      = false;
        if (const auto G = g_pSeatManager->m_seatGrab) {
            for (const auto& S : G->m_surfs)
                grab = grab || sameClientSurface(S, client);
        }
        if (!AGENTDRAG && !HUMANDRAG && !grab)
            co_return;
        m_waitedForHuman = m_waitedForHuman || HUMANDRAG || grab;
        if (since(START) > 5000)
            throw SError{"busy", "this application is being used with another mouse right now"};
        co_await sleep(20);
        requireReady();
    }
}

// ---------------------------------------------------------------- pointer

// Hyprland's own hit test skips windows depending on what the human looks at, so do our own.
CAgent::STarget CAgent::hit(const Vector2D& g) const {
    if (!m_ptr.buttons.empty() && m_ptr.surf)
        return {.win = m_kbWin.lock(), .surf = m_ptr.surf.lock(), .local = g - m_ptr.origin, .origin = m_ptr.origin};

    const auto& WINDOWS = Desktop::windowState()->windows();
    const auto  USABLE  = [&](const PHLWINDOW& w) { return ownsWindow(w) && w->acceptsInput() && !(w->backend().traits().hasModalChild && !w->backend().isX11()); };

    PHLWINDOW   found;
    for (const auto& W : WINDOWS | std::views::reverse) {
        if (USABLE(W) && !W->backend().isX11() && W->hasPopupAt(g)) {
            found = W;
            break;
        }
    }
    const auto INBOX = [&](const PHLWINDOW& w) { return w->geometricBox(IGeometric::GEOMETRIC_GOAL).containsPoint(g); };
    if (!found) {
        for (const auto& W : WINDOWS | std::views::reverse) {
            if (USABLE(W) && W->isFloating() && INBOX(W) && (!Fullscreen::controller()->hasFullscreen(m_ws) || W->isAllowedOverFullscreen())) {
                found = W;
                break;
            }
        }
    }
    if (!found && Fullscreen::controller()->hasFullscreen(m_ws)) {
        if (const auto FS = Fullscreen::controller()->getFullscreenWindow(m_ws); USABLE(FS) && INBOX(FS))
            found = FS;
    } else if (!found) {
        for (const auto& W : WINDOWS) {
            if (USABLE(W) && !W->isFloating() && INBOX(W)) {
                found = W;
                break;
            }
        }
    }
    if (!found)
        return {};

    STarget t{.win = found};
    if (found->backend().isX11()) {
        t.surf  = found->wlSurface()->resource();
        t.local = found->backend().surfaceLocalToBuffer(g - found->position(IGeometric::GEOMETRIC_GOAL));
    } else {
        t.surf = Desktop::viewState()->hitTest().windowSurfaceAt(g, found, t.local);
        if (!t.surf) {
            t.surf  = found->wlSurface()->resource();
            t.local = g - found->position(IGeometric::GEOMETRIC_GOAL);
        }
    }
    t.origin = g - t.local;
    return t;
}

void CAgent::pointTo(const STarget& t) {
    const auto CLIENT = t.surf->client();

    if (m_ptr.client == CLIENT && m_ptr.surf == t.surf) {
        Seat::ptrMotion(CLIENT, t.local);
        Seat::ptrFrame(CLIENT);
        return;
    }

    if (m_ptr.client && m_ptr.client != CLIENT)
        releasePointer();

    if (const auto OTHER = manager->agentOnClient(CLIENT, this, false))
        OTHER->releasePointer();

    if (m_ptr.client)
        Seat::ptrLeave(m_ptr.surf.lock());
    else {
        m_ptr.borrowed = humanPointerIn(CLIENT);
        if (m_ptr.borrowed)
            Seat::ptrLeave(g_pSeatManager->m_state.pointerFocus.lock());
    }

    m_ptr.surf   = t.surf;
    m_ptr.client = CLIENT;
    Seat::ptrEnter(t.surf, t.local);
    Seat::ptrMotion(CLIENT, t.local);
    Seat::ptrFrame(CLIENT);
}

void CAgent::releasePointer() {
    if (!m_ptr.client)
        return;
    const auto CLIENT = m_ptr.client;
    if (m_ptr.surf) {
        for (const auto B : m_ptr.buttons) {
            Seat::ptrButton(CLIENT, B, false);
            Seat::ptrFrame(CLIENT);
        }
        Seat::ptrLeave(m_ptr.surf.lock());
    }
    m_ptr.lost = m_ptr.lost || !m_ptr.buttons.empty();
    if (m_ptr.borrowed && humanPointerIn(CLIENT))
        Seat::ptrEnter(g_pSeatManager->m_state.pointerFocus.lock(), g_pSeatManager->m_lastLocalCoords, true);
    Seat::ptrFrame(CLIENT);

    m_ptr.surf.reset();
    m_ptr.client   = nullptr;
    m_ptr.borrowed = false;
    m_ptr.buttons.clear();
}

void CAgent::handBackPointer() {
    if (m_ptr.client && m_ptr.borrowed)
        releasePointer();
}

void CAgent::onHumanPointerFocus() {
    if (!m_ptr.client)
        return;
    const auto CLIENT = m_ptr.client;
    const auto HUMAN  = humanPointerIn(CLIENT) ? g_pSeatManager->m_state.pointerFocus.lock() : nullptr;

    if (HUMAN) {
        // Hyprland sent `enter` on top of ours. Put the client back into our state, leave
        // properly (releasing buttons where they were pressed) and enter for the human again.
        Seat::ptrLeave(HUMAN);
        if (!m_ptr.buttons.empty() && m_ptr.surf)
            Seat::ptrEnter(m_ptr.surf.lock(), m_pos - m_ptr.origin);
        m_ptr.borrowed = true;
        releasePointer();
    } else if (m_ptr.borrowed) {
        // The human left this client, which it now takes for the end of our visit.
        m_ptr.borrowed = false;
        m_ptr.lost     = !m_ptr.buttons.empty();
        m_ptr.buttons.clear();
        m_ptr.surf.reset();
        m_ptr.client = nullptr;
    }
}

CBox CAgent::cursorDamageBox() const {
    const double W = std::max(m_cursorTexSize.x, 40.0), H = std::max(m_cursorTexSize.y, 40.0);
    return CBox{m_pos.x - 40, m_pos.y - 40, W + 80, H + 80};
}

void CAgent::setPos(const Vector2D& p) {
    const bool SHOW = workspaceVisible() && config.showCursor->value();
    if (SHOW && m_hasPos)
        g_pHyprRenderer->damageBox(cursorDamageBox());
    m_pos    = p;
    m_hasPos = true;
    if (SHOW)
        g_pHyprRenderer->damageBox(cursorDamageBox());

    const auto REL = p - monitorBox().pos();
    manager->emit(m_ws, "cursor",
                  std::format(" x={} y={} pressed={} name={} color={:06x}", num(REL.x), num(REL.y), m_ptr.buttons.empty() ? 0 : 1, encode(m_name), m_color.getAsHex() & 0xffffff));
}

// Keeps the overlay in motion while a click ring fades.
void CAgent::animateFrame() {
    if (workspaceVisible() && m_hasPos)
        g_pHyprRenderer->damageBox(cursorDamageBox());
}

// Moves the pointer. Somebody watching gets a short glide, otherwise it jumps.
Task CAgent::glide(Vector2D to) {
    const auto FROM = m_pos;
    const auto DIST = m_hasPos ? std::hypot(to.x - FROM.x, to.y - FROM.y) : 0.0;
    const int  FULL = config.glideMs->value();
    if (!workspaceVisible() || !config.showCursor->value() || DIST < 4 || FULL <= 0) {
        setPos(to);
        co_return;
    }
    const double DUR   = std::clamp(FULL * std::sqrt(DIST / 600.0), FULL * 0.3, FULL * 1.3);
    const auto   START = Clock::now();
    while (true) {
        const double T = std::min(1.0, since(START) / DUR);
        const double E = 1 - std::pow(1 - T, 3);
        setPos(T >= 1 ? to : FROM + (to - FROM) * E);
        if (T >= 1)
            break;
        co_await sleep(7);
    }
}

// Glide, then put the pointer on whatever is there and give the application one beat to
// react to the hover (buttons that only exist on hover, menus that track the pointer).
Task CAgent::hover(Vector2D to) {
    co_await humanClear();
    co_await glide(to);
    auto t = hit(to);
    if (!t.surf)
        throw SError{"nowindow", "there is no window at this position"};
    co_await clientFree(t.surf->client());
    t = hit(to);
    if (!t.surf)
        throw SError{"nowindow", "there is no window at this position"};
    const bool NEW = m_ptr.surf != t.surf;
    pointTo(t);
    manager->startFrames();
    co_await sleep(NEW ? 14 : 8);
}

void CAgent::press(uint32_t button, const STarget& t) {
    manager->wrapDataDevices(t.surf->client());
    // a click outside closes this agent's open menus of other applications
    for (const auto& P : std::vector(m_popups)) {
        if (P && P->m_surface && P->m_surface->m_surface && P->m_surface->m_surface->client() != t.surf->client())
            P->done();
    }
    if (m_ptr.buttons.empty())
        m_ptr.origin = t.origin;
    m_ptr.buttons.insert(button);
    m_ptr.lost = false;
    Seat::ptrButton(m_ptr.client, button, true);
    Seat::ptrFrame(m_ptr.client);
    m_clickAt = Clock::now();
    ++m_clicks;
    setPos(m_pos);
    manager->startFrames();
}

void CAgent::unpress(uint32_t button) {
    if (!m_ptr.buttons.erase(button) || !m_ptr.client)
        return;
    Seat::ptrButton(m_ptr.client, button, false);
    Seat::ptrFrame(m_ptr.client);
    setPos(m_pos);
}

Task CAgent::doClick(const Args& a) {
    const auto TO     = argPos(a);
    const auto BUTTON = argButton(a);
    const auto MODS   = argMods(a);
    const int  COUNT  = std::clamp<int>(argNum(a, "count", 1), 1, 3);

    co_await hover(TO);
    auto t = hit(TO);
    if (!t.surf)
        throw SError{"nowindow", "the window disappeared"};
    co_await clientFree(t.surf->client());
    setKbWindow(t.win);
    co_await ensureKeyboard();
    t = hit(TO);
    if (!t.surf)
        throw SError{"nowindow", "the window disappeared"};
    pointTo(t);
    changeMods(m_mods, MODS);

    if (COUNT > 1 || m_ptr.borrowed) {
        // In one go: a client shared with the human must see the end of the click before their mouse
        // moves, and a double click must stay one however busy the machine is.
        const uint32_t NOW = nowMs();
        for (int i = 0; i < COUNT; ++i) {
            Seat::timeOverride = NOW + i * 20;
            press(BUTTON, t);
            Seat::timeOverride = NOW + i * 20 + 10;
            unpress(BUTTON);
        }
        Seat::timeOverride = 0;
        changeMods(m_mods, 0);
        co_await sleep(COUNT * 20); // the time stamps are in the past again
    } else {
        press(BUTTON, t);
        co_await sleep(10);
        unpress(BUTTON);
        changeMods(m_mods, 0);
    }
    m_result += std::format(" win=0x{:x}", reinterpret_cast<uintptr_t>(m_kbWin.get()));
}

Task CAgent::doButton(const Args& a, bool down) {
    const auto TO     = argPos(a);
    const auto BUTTON = argButton(a);
    co_await   hover(TO);
    if (!down) {
        unpress(BUTTON);
        co_return;
    }
    auto t = hit(TO);
    if (!t.surf)
        throw SError{"nowindow", "the window disappeared"};
    if (m_ptr.borrowed)
        throw SError{"busy", "the user's mouse is in another window of the same application; use click or drag"};
    setKbWindow(t.win);
    co_await ensureKeyboard();
    pointTo(t);
    press(BUTTON, t);
}

Task CAgent::doDrag(const Args& a) {
    const auto            BUTTON = argButton(a);
    const auto            MODS   = argMods(a);
    const double          MS     = std::clamp(argNum(a, "ms", 250), 0.0, 10000.0);
    std::vector<Vector2D> path;
    std::stringstream     ss(argStr(a, "path"));
    for (std::string p; std::getline(ss, p, ':');) {
        const auto COMMA = p.find(',');
        if (COMMA == std::string::npos)
            throw SError{"proto", "path must be x1,y1:x2,y2"};
        path.push_back(argPos({{"x", p.substr(0, COMMA)}, {"y", p.substr(COMMA + 1)}}));
    }
    if (path.size() < 2)
        throw SError{"proto", "a drag needs at least two points"};

    double total = 0;
    for (size_t i = 1; i < path.size(); ++i)
        total += path[i].distance(path[i - 1]);

    co_await hover(path[0]);
    auto     t = hit(path[0]);
    if (!t.surf)
        throw SError{"nowindow", "the window disappeared"};
    setKbWindow(t.win);
    co_await ensureKeyboard();
    co_await clientFree(t.surf->client());
    pointTo(t);
    changeMods(m_mods, MODS);
    press(BUTTON, t);

    const bool   ATOMIC = m_ptr.borrowed;
    const int    STEPS  = std::clamp<int>(std::max(MS / 8, total / 40), static_cast<int>(path.size()), 600);
    const double WAIT   = MS / STEPS;
    double       carry  = 0;
    for (int s = 1; s <= STEPS; ++s) {
        double   left = total * s / STEPS;
        Vector2D p    = path.back();
        for (size_t i = 1; i < path.size(); ++i) {
            const double LEN = path[i].distance(path[i - 1]);
            if (left <= LEN && LEN > 0) {
                p = path[i - 1] + (path[i] - path[i - 1]) * (left / LEN);
                break;
            }
            left -= LEN;
        }
        setPos(p);
        if (m_ptr.surf) {
            Seat::ptrMotion(m_ptr.client, p - m_ptr.origin);
            Seat::ptrFrame(m_ptr.client);
        }
        carry += WAIT;
        if (!ATOMIC && carry >= 4) {
            co_await sleep(static_cast<int>(carry));
            carry = 0;
            if (m_ptr.lost || !m_ptr.surf)
                throw SError{"busy", "the drag was interrupted because the user took over this application"};
        }
    }
    if (!ATOMIC)
        co_await sleep(12);
    unpress(BUTTON);
    changeMods(m_mods, 0);
}

Task CAgent::doScroll(const Args& a) {
    const auto   TO = argPos(a);
    const double DX = std::clamp(argNum(a, "dx", 0), -100.0, 100.0), DY = std::clamp(argNum(a, "dy", 0), -100.0, 100.0);
    const auto   MODS = argMods(a);
    co_await     hover(TO);
    if (MODS) {
        setKbWindow(hit(TO).win);
        co_await ensureKeyboard();
    }

    const int STEPS = std::max(1, static_cast<int>(std::ceil(std::max(std::abs(DX), std::abs(DY)))));
    for (int i = 0; i < STEPS; ++i) {
        const auto T = hit(TO);
        if (!T.surf)
            throw SError{"nowindow", "the window disappeared"};
        if (m_ptr.surf != T.surf) {
            co_await clientFree(T.surf->client());
            pointTo(T);
        }
        changeMods(m_mods, MODS);
        if (DY != 0)
            Seat::ptrAxis(m_ptr.client, WL_POINTER_AXIS_VERTICAL_SCROLL, DY / STEPS);
        if (DX != 0)
            Seat::ptrAxis(m_ptr.client, WL_POINTER_AXIS_HORIZONTAL_SCROLL, DX / STEPS);
        Seat::ptrFrame(m_ptr.client);
        changeMods(m_mods, 0);
        if (i + 1 < STEPS)
            co_await sleep(6);
    }
}

// ---------------------------------------------------------------- keyboard

void CAgent::setActiveWindow(PHLWINDOW w) {
    const auto OLD = m_activeWin.lock();
    if (OLD == w && w)
        return;
    if (validMapped(OLD) && OLD != Desktop::focusState()->window())
        OLD->backend().setActive(false);
    m_activeWin = w;
    if (validMapped(w)) {
        w->backend().setActive(true);
        w->setSuspended(false);
    }
}

void CAgent::setKbWindow(PHLWINDOW w) {
    if (!w || w->backend().traits().overrideRedirect)
        return;
    if (w->isFloating())
        Desktop::windowState()->raise(w);
    m_kbWin = w;
}

SP<CWLSurfaceResource> CAgent::kbSurface() {
    std::erase_if(m_popups, [](const auto& p) { return !p || !p->m_surface || !p->m_surface->m_surface; });
    if (!m_popups.empty() && m_popups.back()->m_surface->m_mapped)
        return m_popups.back()->m_surface->m_surface.lock();

    auto w = m_kbWin.lock();
    if (!ownsWindow(w)) {
        // the top-most window takes over
        w = nullptr;
        for (const auto& W : Desktop::windowState()->windows() | std::views::reverse) {
            if (ownsWindow(W) && W->acceptsInput() && !W->backend().traits().overrideRedirect) {
                w = W;
                break;
            }
        }
        m_kbWin = w;
    }
    return w ? w->wlSurface()->resource() : nullptr;
}

Task CAgent::ensureKeyboard() {
    const auto START = Clock::now();
    while (true) {
        requireReady();
        const auto SURF = kbSurface();
        if (!SURF)
            throw SError{"nowindow", "there is no window to type into"};
        const auto WIN    = m_kbWin.lock();
        const auto CLIENT = SURF->client();
        const bool X11    = WIN && WIN->backend().isX11();

        if (X11) {
            const auto HUMAN = Desktop::focusState()->window();
            if (HUMAN && HUMAN != WIN && HUMAN->backend().isX11())
                throw SError{"busy", "X11 has only one keyboard focus and the user is in another X11 window"};
        }

        // Do not cut a word in half that the human types into the same application.
        if (m_kb.surf != SURF && humanKeyboardIn(CLIENT) && (since(manager->m_lastHumanKey) < 350 || !g_pInputManager->getKeysFromAllKBs().empty())) {
            m_waitedForHuman = true;
            if (since(START) > 10000)
                throw SError{"busy", "the user is typing in this application"};
            co_await sleep(40);
            continue;
        }

        const bool NEWWINDOW = m_activeWin != m_kbWin;
        if (NEWWINDOW)
            setActiveWindow(WIN);

        if (m_kb.surf != SURF) {
            if (m_kb.client && m_kb.client != CLIENT)
                releaseKeyboard();
            if (const auto OTHER = manager->agentOnClient(CLIENT, this, true))
                OTHER->releaseKeyboard();
            if (m_kb.client)
                Seat::kbLeave(m_kb.surf.lock());
            else {
                m_kb.borrowed = humanKeyboardIn(CLIENT);
                if (m_kb.borrowed) {
                    Seat::kbMods(CLIENT, 0);
                    Seat::kbLeave(g_pSeatManager->m_state.keyboardFocus.lock());
                }
                m_kb.generation = 0;
            }
            m_kb.client = CLIENT;
            holdKeyboard(SURF);
            if (m_kb.generation != keymap->generation()) {
                Seat::kbAgentKeymap(CLIENT);
                m_kb.generation = keymap->generation();
                m_kb.mark       = Seat::kbKeymapMark(CLIENT);
            }
            Seat::kbEnter(SURF);
            Seat::kbMods(CLIENT, 0);
        } else if (m_kb.generation != keymap->generation() || m_kb.mark != Seat::kbKeymapMark(CLIENT)) {
            Seat::kbAgentKeymap(CLIENT);
            Seat::kbMods(CLIENT, 0);
            m_kb.generation = keymap->generation();
            m_kb.mark       = Seat::kbKeymapMark(CLIENT);
        }

        if (X11 && NEWWINDOW) {
            // the X focus travels over another connection than our keys
            co_await sleep(40);
            continue;
        }
        co_return;
    }
}

void CAgent::holdKeyboard(SP<CWLSurfaceResource> surf) {
    m_kb.surf      = surf;
    m_kb.destroyed = surf->m_events.destroy.listen([] { manager->m_rescan = true; });
}

// A menu that had our keyboard focus went away: go back to its window. If the whole window is
// gone, give the application its keymap back.
void CAgent::repairKeyboard() {
    if (!m_kb.client || m_kb.surf)
        return;
    const auto SURF = kbSurface();
    if (SURF && SURF->client() == m_kb.client && !manager->m_stopped) {
        holdKeyboard(SURF);
        Seat::kbEnter(SURF);
        Seat::kbMods(m_kb.client, 0);
    } else
        releaseKeyboard();
}

void CAgent::releaseKeyboard() {
    if (!m_kb.client)
        return;
    const auto CLIENT = m_kb.client;
    if (m_mods)
        changeMods(m_mods, 0);
    if (m_kb.surf)
        Seat::kbLeave(m_kb.surf.lock());
    Seat::kbHumanKeymap(CLIENT);
    if (m_kb.borrowed && humanKeyboardIn(CLIENT)) {
        Seat::kbEnter(g_pSeatManager->m_state.keyboardFocus.lock(), g_pInputManager->getKeysFromAllKBs());
        Seat::kbHumanMods(CLIENT);
    }
    m_kb.destroyed.reset();
    m_kb.surf.reset();
    m_kb.client   = nullptr;
    m_kb.borrowed = false;
}

void CAgent::handBackKeyboard(std::optional<uint32_t> newKey) {
    if (!m_kb.client || !m_kb.borrowed)
        return;
    const auto CLIENT = m_kb.client;
    m_kb.borrowed     = false;
    releaseKeyboard();
    if (!humanKeyboardIn(CLIENT))
        return;
    // the key that brought us here is delivered right after this
    auto keys = g_pInputManager->getKeysFromAllKBs();
    if (newKey)
        std::erase(keys, *newKey);
    Seat::kbEnter(g_pSeatManager->m_state.keyboardFocus.lock(), keys);
    Seat::kbHumanMods(CLIENT);
}

void CAgent::onHumanKeyboardFocus() {
    if (!m_kb.client)
        return;
    const auto CLIENT = m_kb.client;
    if (humanKeyboardIn(CLIENT)) {
        Seat::kbLeave(g_pSeatManager->m_state.keyboardFocus.lock());
        m_kb.borrowed = true;
        releaseKeyboard();
    } else if (m_kb.borrowed) {
        // the client saw the human's `leave`; start over with the next key
        m_kb.borrowed = false;
        releaseKeyboard();
    }
}

void CAgent::changeMods(uint32_t from, uint32_t to) {
    if (from == to || !m_kb.client)
        return;
    uint32_t cur = from;
    for (const auto& M : CAgentKeymap::modifiers()) {
        if ((from ^ to) & M.mask) {
            const bool DOWN = to & M.mask;
            Seat::kbKey(m_kb.client, M.code, DOWN);
            cur = DOWN ? cur | M.mask : cur & ~M.mask;
            Seat::kbMods(m_kb.client, cur);
        }
    }
    m_mods = to;
}

void CAgent::sendStroke(uint32_t code, uint32_t mods) {
    changeMods(m_mods, mods);
    Seat::kbKey(m_kb.client, code, true);
    Seat::kbKey(m_kb.client, code, false);
}

Task CAgent::doType(const Args& a) {
    const auto TEXT = utf8to32(argStr(a, "text"));
    keymap->prepare(TEXT);

    constexpr size_t CHUNK = 32;
    for (size_t i = 0; i < TEXT.size();) {
        co_await humanClear();
        co_await ensureKeyboard();
        const size_t END = std::min(TEXT.size(), i + CHUNK);
        for (; i < END; ++i) {
            auto stroke = keymap->strokeFor(TEXT[i]);
            if (!stroke) {
                if (TEXT[i] < 0x20 || TEXT[i] == 0x7f)
                    continue;
                // more special characters than spare keys, or another agent took the key
                keymap->prepare(std::u32string_view(TEXT).substr(i));
                break;
            }
            sendStroke(stroke->code, stroke->mods);
        }
        changeMods(m_mods, 0);
        manager->startFrames();
        co_await sleep(3);
    }
}

Task CAgent::doKey(const Args& a) {
    const int         HOLD = std::clamp<int>(argNum(a, "hold", 0), 0, 10000);
    std::stringstream ss(argStr(a, "keys"));
    std::vector<CAgentKeymap::SStroke> strokes;
    for (std::string k; ss >> k;)
        strokes.push_back(keymap->parseCombo(k));
    if (strokes.empty())
        throw SError{"proto", "no keys given"};

    for (const auto& S : strokes) {
        co_await humanClear();
        co_await ensureKeyboard();
        if (HOLD > 0) {
            changeMods(m_mods, S.mods);
            Seat::kbKey(m_kb.client, S.code, true);
            const auto CLIENT = m_kb.client;
            co_await   sleep(HOLD);
            if (m_kb.client == CLIENT)
                Seat::kbKey(m_kb.client, S.code, false);
        } else
            sendStroke(S.code, S.mods);
        changeMods(m_mods, 0);
        manager->startFrames();
        co_await sleep(5);
    }
}

Task CAgent::doFocus(const Args& a) {
    co_await humanClear();
    setKbWindow(argWindow(a));
    co_await ensureKeyboard();
}

void CAgent::onPopupGrab(SP<CXDGPopupResource> popup) {
    m_popups.emplace_back(popup);
}

void CAgent::onWindowClosed(PHLWINDOW w) {
    if (m_kbWin == w)
        m_kbWin.reset();
    if (m_activeWin == w)
        m_activeWin.reset();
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
        release();
        m_ws = ws;
        m_pos    = monitorBox().middle();
        m_hasPos = true;
        for (const auto& W : Desktop::windowState()->windows()) {
            if (ownsWindow(W))
                W->m_requestSuppression.activateFocusOnly = true;
        }
        manager->rescan();
        manager->startFrames();
    }
    m_lastGeometry = geometry();
    m_result       = m_lastGeometry;
}

void CAgent::doWindows() {
    if (!m_ws)
        throw SError{"noclaim", "claim a workspace first"};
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
    m_spawnStem = stem;
    m_spawnAt   = Clock::now();
    m_result += std::format(" pid={}", *PID);
}

void CAgent::doMark(const Args& a) {
    requireReady();
    const auto POS = argPos(a);
    SMark      m;
    m.ws    = m_ws;
    m.box   = CBox{POS, Vector2D{std::max(4.0, argNum(a, "w", 60)), std::max(4.0, argNum(a, "h", 60))}};
    m.text  = argStr(a, "text", "");
    m.shape = argStr(a, "shape", "box");
    m.color = m_color;
    m.until = Clock::now() + Ms(static_cast<int>(std::clamp(argNum(a, "ms", 4000), 100.0, 60000.0)));
    m.texBox = m.box.copy().expand(400);
    g_pHyprRenderer->damageBox(m.texBox);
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
        co_await     sleep(static_cast<int>(std::clamp(std::min<double>(NEXT, TIMEOUT - WAITED), 2.0, 50.0)));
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
        m_result       = geometry() + std::format(" x={} y={} user_here={}", num(POS.x), num(POS.y), Clock::now() < m_humanUntil ? 1 : 0);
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
