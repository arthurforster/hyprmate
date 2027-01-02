// The agent's keyboard focus and everything typed with it.
#include "agent.hpp"
#include "keymap.hpp"
#include "manager.hpp"
#include "seat.hpp"

#include <hyprland/src/desktop/view/window/X11Backend.hpp>
#include <hyprland/src/xwayland/XWayland.hpp>
#include <xcb/xcb.h>
#include <xcb/xcbext.h>
#include <ranges>
#include <sstream>

using namespace Hyprmate;
using namespace Desktop::View;

static bool hasXFocus(const PHLWINDOW& w) {
    const auto* X11 = dynamic_cast<const CX11Backend*>(&w->backend());
    return X11 && g_pXWayland && g_pXWayland->m_wm && X11->m_xwaylandSurface && g_pXWayland->m_wm->m_focusedSurface == X11->m_xwaylandSurface;
}

void CAgent::setActiveWindow(PHLWINDOW w) {
    const auto OLD = m_activeWin.lock();
    // Deactivating an X11 window while the human is in another one (or nowhere) would do the
    // opposite and give it the X focus, see CXWM::activateSurface.
    const auto HUMAN = Desktop::focusState()->window();
    if (validMapped(OLD) && OLD != w && OLD != HUMAN && (!OLD->backend().isX11() || (hasXFocus(OLD) && HUMAN && !HUMAN->backend().isX11())))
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
    m_kbWin    = w;
    m_kbChosen = true;
}

// The menu that gets the keys, if one is open.
WP<CWLSurfaceResource> CAgent::openMenu() {
    std::erase_if(m_popups, [](const auto& p) { return !p || !p->m_surface || !p->m_surface->m_surface; });
    return !m_popups.empty() && m_popups.back()->m_surface->m_mapped ? m_popups.back()->m_surface->m_surface : WP<CWLSurfaceResource>{};
}

// The application needs a moment to close its menu. What comes earlier is lost with it.
Task CAgent::menuCloses(WP<CWLSurfaceResource> menu) {
    // Counted, not timed: a busy machine gets more time.
    for (int i = 0; menu && openMenu() == menu && i < 40; ++i)
        co_await sleep(5);
}

// Any popup of the window in use. Chromium does not ask for the keyboard when it opens a drop-down list, so
// openMenu() does not know that one.
WP<CWLSurfaceResource> CAgent::openPopup() {
    if (const auto MENU = openMenu())
        return MENU;
    const auto             W = m_kbWin.lock();
    WP<CWLSurfaceResource> found;
    if (validMapped(W) && !W->backend().isX11() && W->popupHead()) {
        const auto LOOK = [](const SP<CPopup>& p, void* data) {
            if (p->mapped() && p->wlSurface() && p->wlSurface()->resource())
                *static_cast<WP<CWLSurfaceResource>*>(data) = p->wlSurface()->resource();
        };
        W->popupHead()->breadthfirst(LOOK, &found);
    }
    return found;
}

// To be called before a key or click that may close a popup.
void CAgent::mayClosePopup() {
    m_closingPopup = openPopup();
    if (m_closingPopup)
        m_closingAt = Clock::now();
}

// Until a drop-down list is gone and for a moment longer, clicks and scrolling come to nothing.
Task CAgent::popupCloses() {
    // Firefox draws lists into a subsurface of its window, so nothing tells whether one is open. It takes
    // them down 0.1 s after the choice or later.
    if (const auto LEFT = 250 - since(m_innerMenuAt); LEFT > 0)
        co_await sleep(static_cast<int>(LEFT));

    const auto POPUP = std::exchange(m_closingPopup, {});
    if (since(std::exchange(m_closingAt, {})) > 1000)
        co_return;
    for (int i = 0; POPUP && POPUP->m_mapped && openPopup() == POPUP && i < 60; ++i)
        co_await sleep(5);
    if (!openPopup()) // else it is a submenu
        co_await sleep(100);
}

SP<CWLSurfaceResource> CAgent::kbSurface() {
    if (const auto MENU = openMenu().lock())
        return MENU;

    auto w = m_kbWin.lock();
    if (!ownsWindow(w)) {
        // At first the top-most window has the focus. But if the one that had it is gone, the
        // agent must choose: what it wanted to type there may do harm elsewhere.
        if (m_kbChosen)
            return nullptr;
        w = nullptr;
        for (const auto& W : Desktop::windowState()->windows() | std::views::reverse) {
            if (ownsWindow(W) && W->acceptsInput() && !W->backend().traits().overrideRedirect) {
                w = W;
                break;
            }
        }
        setKbWindow(w);
    }
    return w ? w->wlSurface()->resource() : nullptr;
}

// A question to the X server on Hyprland's connection: which window has the focus?
class CFocusQuery {
  public:
    CFocusQuery() : m_connection(connection()), m_cookie(xcb_get_input_focus(m_connection)) {
        xcb_flush(m_connection);
    }
    ~CFocusQuery() {
        if (!m_answered && alive())
            xcb_discard_reply(m_connection, m_cookie.sequence);
    }
    CFocusQuery(const CFocusQuery&)                        = delete;
    CFocusQuery&             operator=(const CFocusQuery&) = delete;

    static xcb_connection_t* connection() {
        return g_pXWayland && g_pXWayland->m_wm ? g_pXWayland->m_wm->getConnection() : nullptr;
    }
    bool alive() const {
        return m_connection && m_connection == connection();
    }
    std::optional<xcb_window_t> answer() {
        void*                reply = nullptr;
        xcb_generic_error_t* error = nullptr;
        m_answered                 = xcb_poll_for_reply(m_connection, m_cookie.sequence, &reply, &error) != 0;
        std::optional<xcb_window_t> focus;
        if (m_answered)
            focus = reply ? static_cast<xcb_get_input_focus_reply_t*>(reply)->focus : xcb_window_t{XCB_WINDOW_NONE};
        free(reply);
        free(error);
        // Looking for the answer may have picked up events that Hyprland now would not notice.
        g_pXWayland->m_wm->onEvent(-1, WL_EVENT_READABLE);
        return focus;
    }

  private:
    xcb_connection_t*            m_connection;
    xcb_get_input_focus_cookie_t m_cookie;
    bool                         m_answered = false;
};

// The X focus travels over another connection than our keys and could arrive after them, so wait
// until the X server confirms it.
Task CAgent::xFocusArrived(PHLWINDOW w) {
    const auto SURFACE = dynamic_cast<const CX11Backend&>(w->backend()).m_xwaylandSurface;
    const auto START   = Clock::now();
    while (SURFACE && CFocusQuery::connection()) {
        CFocusQuery                 query;
        std::optional<xcb_window_t> focus;
        while (!focus) {
            co_await sleep(3);
            requireReady();
            if (!query.alive())
                throw SError{"nowindow", "the X server is gone"};
            if (since(START) > 10000)
                throw SError{"busy", "the X server does not answer"};
            m_kb.used = Clock::now();
            focus     = query.answer();
        }
        // Some programs take the focus themselves when asked to, or pass it on to a window inside.
        if (!SURFACE || *focus == SURFACE->m_xID || since(START) > 300)
            co_return;
    }
}

// The client has read everything it was sent so far. Qt applies a new keyboard focus only after asking
// the compositor in return, and loses keys that come earlier.
Task CAgent::answered(PHLWINDOW w) {
    if (!w || w->backend().isX11())
        co_return;
    bool       pong     = false;
    const auto LISTENER = w->backend().m_events.pong.listen([&pong] { pong = true; });
    w->backend().ping();
    // Counted, not timed: a busy machine gets more time. A program that hangs does not hold us up for long.
    for (int i = 0; !pong && i < 50; ++i)
        co_await sleep(i < 10 ? 1 : 4);
}

Task CAgent::ensureKeyboard() {
    const auto START    = Clock::now();
    int        xAnswers = 0;
    while (true) {
        requireReady();
        const auto SURF = kbSurface();
        if (!SURF)
            throw SError{"nowindow", m_kbChosen ? "the window that had the keyboard focus is gone, click or focus another one first" : "there is no window to type into"};
        const auto WIN    = m_kbWin.lock();
        const auto CLIENT = SURF->client();
        const bool X11    = WIN && WIN->backend().isX11();

        if (X11) {
            const auto HUMAN = Desktop::focusState()->window();
            if (HUMAN && HUMAN != WIN && HUMAN->backend().isX11())
                throw SError{"busy", "X11 has only one keyboard focus and the user is in another X11 window"};
        }

        // Do not cut a word in half that the human types into the same application.
        if (m_kb.surf != SURF && Seat::humanKeyboardIn(CLIENT) && (since(manager->m_lastHumanKey) < 350 || !g_pInputManager->getKeysFromAllKBs().empty())) {
            m_waitedForHuman = true;
            if (since(START) > 10000)
                throw SError{"busy", "the user is typing in this application"};
            co_await sleep(40);
            continue;
        }

        // Nor what another agent types. That one pauses for a few milliseconds at most.
        const auto OTHER = manager->agentOnClient(CLIENT, this, true);
        if (OTHER && (OTHER->m_kb.held || since(OTHER->m_kb.used) < 80)) {
            if (since(START) > 10000)
                throw SError{"busy", "another agent is typing in this application"};
            co_await sleep(20);
            continue;
        }
        m_kb.used = Clock::now();

        const bool XFOCUS = !X11 || hasXFocus(WIN);
        if (!XFOCUS || m_kb.surf != SURF || m_activeWin != m_kbWin)
            setActiveWindow(WIN);

        const bool MOVED = m_kb.surf != SURF;
        if (MOVED) {
            if (m_kb.client && m_kb.client != CLIENT)
                releaseKeyboard();
            if (OTHER)
                OTHER->releaseKeyboard();
            if (m_kb.client)
                Seat::kbLeave(m_kb.surf.lock());
            else {
                m_kb.borrowed = Seat::humanKeyboardIn(CLIENT);
                if (m_kb.borrowed) {
                    Seat::kbMods(CLIENT, 0);
                    Seat::kbLeave(g_pSeatManager->m_state.keyboardFocus.lock());
                }
            }
            m_kb.client = CLIENT;
            holdKeyboard(SURF);
            manager->wrapDataDevices(CLIENT);
            m_offer = Seat::offerSelection(CLIENT, m_selection.lock());
            if (!Seat::kbHasAgentKeymap(CLIENT))
                Seat::kbAgentKeymap(CLIENT);
            Seat::kbEnter(SURF);
            Seat::kbMods(CLIENT, 0);
        } else if (!Seat::kbHasAgentKeymap(CLIENT)) {
            Seat::kbAgentKeymap(CLIENT);
            Seat::kbMods(CLIENT, 0);
        }

        if (!XFOCUS) {
            if (++xAnswers > 5)
                throw SError{"nowindow", "this X11 program gives the keyboard focus to another of its windows, probably a dialog; click that one"};
            co_await xFocusArrived(WIN);
            continue;
        }
        if (MOVED) {
            co_await answered(WIN);
            continue; // things may have changed meanwhile
        }
        offerSelection();
        co_return;
    }
}

void CAgent::holdKeyboard(SP<CWLSurfaceResource> surf) {
    m_kb.surf      = surf;
    m_kb.destroyed = surf->m_events.destroy.listen([] { manager->rescan(); });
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

void CAgent::releaseKeys() {
    if (m_kb.held)
        Seat::kbKey(m_kb.client, m_kb.held.value(), false);
    m_kb.held.reset();
    changeMods(m_mods, 0);
}

void CAgent::releaseKeyboard(std::optional<uint32_t> newKey) {
    if (!m_kb.client)
        return;
    const auto CLIENT = m_kb.client;
    releaseKeys();
    if (m_kb.surf)
        Seat::kbLeave(m_kb.surf.lock());
    Seat::kbHumanKeymap(CLIENT);
    if (m_kb.borrowed && Seat::humanKeyboardIn(CLIENT)) {
        auto keys = g_pInputManager->getKeysFromAllKBs();
        if (newKey)
            std::erase(keys, *newKey);
        Seat::offerSelection(CLIENT, g_pSeatManager->m_selection.currentSelection.lock());
        Seat::kbEnter(g_pSeatManager->m_state.keyboardFocus.lock(), keys, true);
        Seat::kbHumanMods(CLIENT);
    }
    m_kb.destroyed.reset();
    m_kb.surf.reset();
    m_kb.client   = nullptr;
    m_kb.borrowed = false;
}

void CAgent::handBackKeyboard(std::optional<uint32_t> newKey) {
    if (m_kb.client && m_kb.borrowed)
        releaseKeyboard(newKey);
}

void CAgent::onHumanKeyboardFocus() {
    if (!m_kb.client)
        return;
    if (Seat::humanKeyboardIn(m_kb.client)) {
        // Hyprland sent `enter` on top of ours
        const auto HUMAN = g_pSeatManager->m_state.keyboardFocus.lock();
        if (HUMAN != m_kb.surf)
            Seat::kbLeave(HUMAN);
        m_kb.borrowed = true;
        releaseKeyboard();
    } else if (m_kb.borrowed)
        releaseKeyboard(); // the client saw the human's `leave`; start over with the next key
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
    auto TEXT = utf8to32(argStr(a, "text"));
    for (size_t at = 0; (at = TEXT.find(U"\r\n", at)) != std::u32string::npos;)
        TEXT.erase(at, 1); // one line end, not two
    keymap->prepare(TEXT);

    constexpr size_t            CHUNK = 32;
    std::optional<PHLWINDOWREF> target;
    for (size_t i = 0; i < TEXT.size();) {
        co_await humanClear();
        co_await ensureKeyboard();
        if (!target)
            target = m_kbWin;
        else if (*target != m_kbWin)
            throw SError{"nowindow", std::format("a new window took the keyboard focus after {} characters", i)};
        const size_t START = i, END = std::min(TEXT.size(), i + CHUNK);
        for (; i < END; ++i) {
            auto stroke = keymap->strokeFor(TEXT[i]);
            if (!stroke) {
                if (TEXT[i] < 0x20 || TEXT[i] == 0x7f)
                    continue;
                // More special characters than spare keys, or another agent took the key. Press at
                // least one of them before pausing, or two agents could take them from each other forever.
                if (i == START)
                    keymap->prepare(std::u32string_view(TEXT).substr(i));
                break;
            }
            sendStroke(stroke->code, stroke->mods);
        }
        changeMods(m_mods, 0);
        if (i == START)
            continue;
        manager->startFrames();
        co_await sleep(3);
    }
}

Task CAgent::doKey(const Args& a) {
    static const std::set<uint32_t>    CLOSES_MENUS = {KEY_ESC, KEY_ENTER, KEY_KPENTER, KEY_SPACE};
    const int                          HOLD         = static_cast<int>(std::clamp(argNum(a, "hold", 0), 0.0, 10000.0));
    std::stringstream                  ss(argStr(a, "keys"));
    std::vector<CAgentKeymap::SStroke> strokes;
    for (std::string k; ss >> k;)
        strokes.push_back(keymap->parseCombo(k));
    if (strokes.empty())
        throw SError{"proto", "no keys given"};

    for (const auto& S : strokes) {
        co_await humanClear();
        co_await ensureKeyboard();
        const bool CLOSES = CLOSES_MENUS.contains(S.code);
        const auto MENU   = CLOSES ? openMenu() : WP<CWLSurfaceResource>{};
        if (CLOSES)
            mayClosePopup();
        if (HOLD > 0) {
            changeMods(m_mods, S.mods);
            Seat::kbKey(m_kb.client, S.code, true);
            m_kb.held = S.code;
            co_await sleep(HOLD);
        } else
            sendStroke(S.code, S.mods);
        releaseKeys();
        // Only visible ones: foot has a subsurface that it never shows.
        const auto VISIBLE = [](const auto& s) { return s && s->m_surface && s->m_surface->m_mapped; };
        if (const auto SURF = m_kb.surf.lock(); CLOSES && SURF && std::ranges::any_of(SURF->m_subsurfaces, VISIBLE))
            m_innerMenuAt = Clock::now();
        manager->startFrames();
        co_await sleep(5);
        co_await menuCloses(MENU);
    }
}

// Typing takes long in programs that work on every single character, and a line break in a chat sends
// the message. A paste is one step.
Task CAgent::doPaste(const Args& a) {
    const auto CLIP   = makeShared<CClip>(a);
    const auto STROKE = keymap->parseCombo(argStr(a, "keys", "ctrl+v"));
    co_await humanClear();
    co_await ensureKeyboard();
    if (const auto WIN = m_kbWin.lock(); WIN && WIN->backend().isX11())
        throw SError{"failed", "X11 programs only know the user's clipboard, use type"};

    setSelection(CLIP);
    m_clip = CLIP;
    sendStroke(STROKE.code, STROKE.mods);
    releaseKeys();
    manager->startFrames();
    for (const auto START = Clock::now(); !CLIP->delivered() && since(START) < 3000;)
        co_await sleep(5);
    // Programs read in the background and insert later. A Return right behind it would come first, so
    // wait until the window has drawn something new.
    if (CLIP->delivered()) {
        for (const auto START = Clock::now(); since(START) < 300 && (m_lastCommit < START || since(m_lastCommit) < 20);)
            co_await sleep(5);
    }
    m_result = std::format(" taken={}", CLIP->taken() ? 1 : 0);
}

void CAgent::setSelection(SP<IDataSource> source) {
    if (source == m_selection)
        return;
    if (source)
        source->markUsed();
    if (const auto OLD = m_selection.lock())
        OLD->cancelled();
    m_selection = source;
    m_clip.reset();
    if (m_kb.client)
        m_offer = Seat::offerSelection(m_kb.client, source);
}

// Hyprland revokes all offers when the human copies something or changes the focus.
void CAgent::offerSelection() {
    const auto SOURCE = m_selection.lock();
    if (SOURCE && (!m_offer || m_offer->m_dead))
        m_offer = Seat::offerSelection(m_kb.client, SOURCE);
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

// The human took a window of ours to another workspace: it is theirs now.
void CAgent::onWindowLeft(PHLWINDOW w) {
    if (m_ptr.win == w)
        releasePointer();
    if (m_kbWin == w || m_activeWin == w) {
        m_popups.clear();
        releaseKeyboard();
        setActiveWindow(nullptr);
        onWindowClosed(w);
    }
    forgetProgram(w->backend().pid());
}
