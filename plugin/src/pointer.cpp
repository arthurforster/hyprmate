// The agent's pointer: finding the window under it, borrowing the application, gestures.
#include "agent.hpp"
#include "keymap.hpp"
#include "manager.hpp"
#include "seat.hpp"

#include <cmath>
#include <ranges>
#include <sstream>

#include <hyprland/src/managers/fullscreen/FullscreenController.hpp>

using namespace Hyprmate;
using namespace Desktop::View;

static uint32_t argMods(const Args& a) {
    return CAgentKeymap::parseMods(argStr(a, "mods", ""));
}

static uint32_t argButton(const Args& a) {
    static const std::unordered_map<std::string, uint32_t> BUTTONS = {{"left", BTN_LEFT}, {"right", BTN_RIGHT}, {"middle", BTN_MIDDLE}, {"back", BTN_SIDE}, {"forward", BTN_EXTRA}};
    const auto                                             IT      = BUTTONS.find(argStr(a, "button", "left"));
    if (IT == BUTTONS.end())
        throw SError{"proto", "unknown button"};
    return IT->second;
}

CAgent::STarget CAgent::target(const Vector2D& g) const {
    auto t = hit(g);
    if (!t.surf)
        throw SError{"nowindow", "there is no window at this position"};
    return t;
}

// Hyprland's own hit test skips windows depending on what the human looks at, so do our own.
// A window that closes is unmapped at once, but its surface can live on for a while.
bool CAgent::pointerSurfaceMapped() const {
    return m_ptr.surf && m_ptr.surf->m_mapped;
}

CAgent::STarget CAgent::hit(const Vector2D& g) const {
    if (!m_ptr.buttons.empty() && pointerSurfaceMapped())
        return {.win = m_ptr.win.lock(), .surf = m_ptr.surf.lock(), .origin = m_ptr.origin, .scale = m_ptr.scale};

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
    if (found->backend().isX11())
        t.scale = found->backend().surfaceLocalToBuffer({1, 1}).x;
    else {
        Vector2D local;
        t.surf   = Desktop::viewState()->hitTest().windowSurfaceAt(g, found, local);
        t.origin = g - local;
    }
    if (!t.surf) {
        t.surf   = found->wlSurface()->resource();
        t.origin = found->position(IGeometric::GEOMETRIC_GOAL);
    }
    return t;
}

void CAgent::sendMotion() {
    Seat::ptrMotion(m_ptr.client, (m_pos - m_ptr.origin) * m_ptr.scale);
    Seat::ptrFrame(m_ptr.client);
}

void CAgent::pointTo(const STarget& t) {
    const auto CLIENT = t.surf->client();

    if (m_ptr.client == CLIENT && m_ptr.surf == t.surf) {
        m_ptr.origin = t.origin;
        m_ptr.scale  = t.scale;
        sendMotion();
        return;
    }

    if (m_ptr.client != CLIENT || !pointerSurfaceMapped())
        releasePointer();

    if (const auto OTHER = manager->agentOnClient(CLIENT, this, false))
        OTHER->releasePointer();

    if (m_ptr.client)
        Seat::ptrLeave(m_ptr.surf.lock());
    else {
        m_ptr.borrowed = Seat::humanPointerIn(CLIENT);
        if (m_ptr.borrowed)
            Seat::ptrLeave(g_pSeatManager->m_state.pointerFocus.lock());
    }

    m_ptr.win       = t.win;
    m_ptr.surf      = t.surf;
    m_ptr.client    = CLIENT;
    m_ptr.origin    = t.origin;
    m_ptr.scale     = t.scale;
    m_ptr.destroyed = t.surf->m_events.destroy.listen([] { manager->rescan(); });
    Seat::ptrEnter(t.surf, (m_pos - m_ptr.origin) * m_ptr.scale);
    sendMotion();
}

// Where the human's mouse is on this surface. Hyprland only keeps the position up to date while
// the mouse moves, not when it enters.
static Vector2D humanPosition(SP<CWLSurfaceResource> surf) {
    const auto HL  = CWLSurface::fromResource(surf);
    const auto BOX = HL ? HL->getSurfaceBoxGlobal() : std::nullopt;
    if (!BOX)
        return g_pSeatManager->m_lastLocalCoords;
    const auto LOCAL = g_pInputManager->getMouseCoordsInternal() - BOX->pos();
    const auto WIN   = CWindow::fromView(HL->view());
    return WIN && WIN->backend().isX11() ? WIN->backend().surfaceLocalToBuffer(LOCAL) : LOCAL;
}

void CAgent::releasePointer(bool humanEntered) {
    if (!m_ptr.client)
        return;
    const auto CLIENT = m_ptr.client;
    for (const auto B : m_ptr.buttons) {
        Seat::ptrButton(CLIENT, B, false);
        Seat::ptrFrame(CLIENT);
    }
    Seat::ptrLeave(m_ptr.surf.lock());
    m_ptr.lost = m_ptr.lost || !m_ptr.buttons.empty();
    if (m_ptr.borrowed && Seat::humanPointerIn(CLIENT)) {
        const auto HUMAN = g_pSeatManager->m_state.pointerFocus.lock();
        Seat::ptrEnter(HUMAN, humanEntered ? humanPosition(HUMAN) : g_pSeatManager->m_lastLocalCoords, true);
    }
    Seat::ptrFrame(CLIENT);

    m_ptr.destroyed.reset();
    m_ptr.win.reset();
    m_ptr.surf.reset();
    m_ptr.client   = nullptr;
    m_ptr.borrowed = false;
    m_ptr.buttons.clear();
}

// The window or menu under the pointer is gone, perhaps with its whole client. Another program can
// get the same address for its client, so do not remember it.
void CAgent::repairPointer() {
    if (m_ptr.client && !m_ptr.surf)
        releasePointer();
}

void CAgent::handBackPointer() {
    if (m_ptr.client && m_ptr.borrowed)
        releasePointer();
}

void CAgent::onHumanPointerFocus() {
    if (!m_ptr.client)
        return;
    if (Seat::humanPointerIn(m_ptr.client)) {
        // Hyprland sent `enter` on top of ours. Put the client back into our state, leave
        // properly (releasing buttons where they were pressed) and enter for the human again.
        const auto HUMAN = g_pSeatManager->m_state.pointerFocus.lock();
        if (HUMAN != m_ptr.surf) {
            Seat::ptrLeave(HUMAN);
            if (!m_ptr.buttons.empty() && m_ptr.surf)
                Seat::ptrEnter(m_ptr.surf.lock(), (m_pos - m_ptr.origin) * m_ptr.scale);
        }
        if (!m_ptr.buttons.empty() && m_ptr.surf)
            sendMotion();
        m_ptr.borrowed = true;
        releasePointer(true);
    } else if (m_ptr.borrowed) {
        // The human left this client, which it now takes for the end of our visit.
        m_ptr.borrowed = false;
        m_ptr.lost     = !m_ptr.buttons.empty();
        m_ptr.buttons.clear();
        m_ptr.destroyed.reset();
        m_ptr.win.reset();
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
    co_await popupCloses();
    co_await humanClear();
    co_await glide(to);
    co_await clientFree(target(to).surf->client());
    const auto T   = target(to);
    const bool NEW = m_ptr.surf != T.surf;
    pointTo(T);
    co_await sleep(NEW ? 14 : 8);
}

// Everything a click needs, true at the same moment: the pointer on the spot, the keyboard focus
// in its window, and nobody else in the middle of a gesture there.
Task CAgent::aim(Vector2D to) {
    co_await hover(to);
    while (true) {
        setKbWindow(target(to).win);
        co_await ensureKeyboard();
        const auto T = target(to);
        if (userOf(T.surf->client()) == USER_NOBODY) {
            pointTo(T);
            co_return;
        }
        co_await clientFree(T.surf->client());
    }
}

void CAgent::press(uint32_t button) {
    manager->wrapDataDevices(m_ptr.client);
    // a click outside closes this agent's open menus of other applications
    for (const auto& P : std::vector(m_popups)) {
        if (P && P->m_surface && P->m_surface->m_surface && P->m_surface->m_surface->client() != m_ptr.client)
            P->done();
    }
    mayClosePopup();
    m_ptr.buttons.insert(button);
    m_ptr.lost = false;
    Seat::ptrButton(m_ptr.client, button, true);
    Seat::ptrFrame(m_ptr.client);
    m_clickAt = Clock::now();
    if (m_ptr.surf && m_ptr.surf->m_role->role() == SURFACE_ROLE_SUBSURFACE)
        m_innerMenuAt = m_clickAt;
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
    const int  COUNT  = static_cast<int>(std::clamp(argNum(a, "count", 1), 1.0, 3.0));

    co_await aim(TO);
    changeMods(m_mods, MODS);
    const auto MENU = openMenu();

    if (COUNT > 1 || m_ptr.borrowed) {
        // In one go: a client shared with the human must see the end of the click before their mouse
        // moves, and a double click must stay one however busy the machine is.
        const uint32_t NOW = nowMs();
        for (int i = 0; i < COUNT; ++i) {
            Seat::timeOverride = NOW + i * 20;
            press(BUTTON);
            Seat::timeOverride = NOW + i * 20 + 10;
            unpress(BUTTON);
        }
        Seat::timeOverride = 0;
        changeMods(m_mods, 0);
        co_await sleep(COUNT * 20); // the time stamps are in the past again
    } else {
        press(BUTTON);
        m_ownButton = BUTTON;
        co_await sleep(10);
        unpress(BUTTON);
        changeMods(m_mods, 0);
    }
    co_await menuCloses(MENU);
    m_result += std::format(" win=0x{:x}", reinterpret_cast<uintptr_t>(m_kbWin.get()));
}

Task CAgent::doButton(const Args& a, bool down) {
    const auto BUTTON = argButton(a);
    if (!down) {
        // lets go of the button even if there is nothing to point at any more
        std::exception_ptr error;
        try {
            co_await hover(argPos(a));
        } catch (...) { error = std::current_exception(); }
        unpress(BUTTON);
        if (error)
            std::rethrow_exception(error);
        co_return;
    }
    co_await aim(argPos(a));
    if (m_ptr.borrowed)
        throw SError{"busy", "the user's mouse is in another window of the same application; use click or drag"};
    press(BUTTON);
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

    co_await aim(path[0]);
    changeMods(m_mods, MODS);
    press(BUTTON);
    m_ownButton = BUTTON;

    const bool ATOMIC = m_ptr.borrowed;
    const int  STEPS  = std::clamp<int>(std::max(MS / 8, total / 40), std::min<int>(path.size(), 600), 600);
    const auto START  = Clock::now();
    size_t     at     = 1; // the pointer is between path[at - 1] and path[at]
    double     passed = 0; // length of everything before
    for (int s = 1; s <= STEPS; ++s) {
        const double DONE = total * s / STEPS;
        double       len  = path[at].distance(path[at - 1]);
        while (at + 1 < path.size() && passed + len < DONE) {
            passed += len;
            ++at;
            len = path[at].distance(path[at - 1]);
        }
        setPos(len > 0 && s < STEPS ? path[at - 1] + (path[at] - path[at - 1]) * std::clamp((DONE - passed) / len, 0.0, 1.0) : path[at]);
        if (m_ptr.surf)
            sendMotion();
        // by the clock: a busy machine must not make the drag longer
        const int AHEAD = static_cast<int>(MS * s / STEPS) - static_cast<int>(since(START));
        if (!ATOMIC && AHEAD >= 4) {
            co_await sleep(AHEAD);
            if (m_ptr.lost)
                throw SError{"busy", "the drag was interrupted because the user took over this application or window"};
            if (!pointerSurfaceMapped())
                throw SError{"nowindow", "the window closed during the drag"};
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
    co_await hover(TO);
    const int STEPS = std::max(1, static_cast<int>(std::ceil(std::max(std::abs(DX), std::abs(DY)))));
    for (int i = 0; i < STEPS; ++i) {
        if (MODS) {
            setKbWindow(target(TO).win);
            co_await ensureKeyboard();
        }
        if (m_ptr.surf != target(TO).surf) {
            co_await clientFree(target(TO).surf->client());
            pointTo(target(TO));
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
