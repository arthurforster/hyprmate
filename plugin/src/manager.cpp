#include "manager.hpp"
#include "keymap.hpp"
#include "seat.hpp"

#include <fstream>
#include <format>
#include <iterator>
#include <ranges>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <hyprland/src/desktop/view/WLSurface.hpp>
#include <hyprland/src/state/workspace/Resolver.hpp>
#include <hyprland/src/state/workspace/State.hpp>

using namespace Hyprmate;
using namespace Desktop::View;

constexpr size_t MAX_CONNECTIONS = 64;

PHLWORKSPACE     CManager::findWorkspace(const std::string& sel) {
    const auto TARGET = State::Workspace::resolver()->getWorkspaceTargetFromString(sel);
    return TARGET.valid() ? State::Workspace::state()->find(TARGET) : nullptr;
}

CManager::CManager() {
    // Can fail. Hyprland unloads a plugin that throws without asking it to clean up, so this
    // comes before everything that would still point to our code then.
    openSocket();
    m_stopPath = g_pCompositor->m_instancePath + "/.hyprmate.stopped";
    m_stopped  = access(m_stopPath.c_str(), F_OK) == 0;

    m_tickTimer  = makeShared<CEventLoopTimer>(std::nullopt, [this](SP<CEventLoopTimer>, void*) { guarded([this] { tick(); }); }, nullptr);
    m_frameTimer = makeShared<CEventLoopTimer>(std::nullopt, [this](SP<CEventLoopTimer>, void*) { guarded([this] { frames(); }); }, nullptr);
    g_pEventLoopManager->addTimer(m_tickTimer);
    g_pEventLoopManager->addTimer(m_frameTimer);

    auto& E = Event::bus()->m_events;
    m_listeners.push_back(E.input.mouse.move.listen([this](const Vector2D&, Event::SCallbackInfo&) {
        for (auto* A : agents())
            A->handBackPointer();
    }));
    m_listeners.push_back(E.input.mouse.button.listen([this](const IPointer::SButtonEvent&, Event::SCallbackInfo&) { onHumanInput(false, std::nullopt); }));
    m_listeners.push_back(E.input.mouse.axis.listen([this](const IPointer::SAxisEvent&, Event::SCallbackInfo&) { onHumanInput(false, std::nullopt); }));
    m_listeners.push_back(E.input.keyboard.key.listen([this](const IKeyboard::SKeyEvent& e, Event::SCallbackInfo&) { onHumanInput(true, e.keycode); }));
    m_ptrFocusListener = g_pSeatManager->m_events.pointerFocusChange.listen([this] {
        for (auto* A : agents())
            A->onHumanPointerFocus();
    });
    m_kbFocusListener  = g_pSeatManager->m_events.keyboardFocusChange.listen([this] {
        for (auto* A : agents())
            A->onHumanKeyboardFocus();
    });

    m_listeners.push_back(E.window.create.listen([this](PHLWINDOW w) { onWindowCreate(w); }));
    m_listeners.push_back(E.window.openEarly.listen([this](PHLWINDOW w) { onWindowOpenEarly(w); }));
    m_listeners.push_back(E.window.openLate.listen([this](PHLWINDOW w) { onWindowOpenLate(w); }));
    m_listeners.push_back(E.window.close.listen([this](PHLWINDOW w) {
        m_adopted.erase(w.get());
        m_quiet.erase(w.get());
        if (w->m_workspace) {
            emitWindow(w, "close");
            dirty(w->m_workspace);
        }
        for (auto* A : agents())
            A->onWindowClosed(w);
        rescan();
    }));
    m_listeners.push_back(E.window.moveToWorkspace.listen([this](PHLWINDOW w, PHLWORKSPACE ws) {
        keepQuiet(w, agentForWorkspace(ws) != nullptr);
        for (auto* A : agents()) {
            if (A->m_ws && A->m_ws != ws)
                A->onWindowLeft(w);
        }
        dirty(ws);
        rescan();
    }));
    m_listeners.push_back(E.view.create.listen([this](PHLVIEW) {
        if (!agents().empty())
            wrapPopups();
        rescan();
    }));
    m_listeners.push_back(E.view.destroy.listen([this](const Event::SViewDestroyEvent&) { rescan(); }));
    // whatever changes the size, scale or visibility of a workspace
    m_listeners.push_back(E.workspace.active.listen([this](PHLWORKSPACE) { rescan(); }));
    m_listeners.push_back(E.workspace.specialActive.listen([this](PHLWORKSPACE, PHLMONITOR) { rescan(); }));
    m_listeners.push_back(E.workspace.moveToMonitor.listen([this](PHLWORKSPACE, PHLMONITOR) { rescan(); }));
    m_listeners.push_back(E.workspace.createdLate.listen([this](PHLWORKSPACEREF) { rescan(); }));
    m_listeners.push_back(E.workspace.renamed.listen([this](PHLWORKSPACEREF) { rescan(); }));
    m_listeners.push_back(E.monitor.layoutChanged.listen([this] { rescan(); }));
    m_listeners.push_back(E.config.reloaded.listen([this] {
        guarded([this] { m_stopKey.apply(); }); // also after the plugin was loaded, Hyprland reads its configuration then
        rescan();
    }));
    m_listeners.push_back(E.render.stage.listen([this](const Event::SRenderStageEvent& e) { render(e); }));
}

CManager::~CManager() {
    m_listeners.clear();
    m_ptrFocusListener.reset();
    m_kbFocusListener.reset();
    m_watched.clear();

    for (const auto& W : m_wrappedPopups) {
        if (W.popup && W.popup->m_resource)
            W.popup->m_resource->requests.grab = W.original;
    }
    for (const auto& W : m_wrappedDevices) {
        if (W.device && W.device->m_resource)
            W.device->m_resource->requests.startDrag = W.drag, W.device->m_resource->requests.setSelection = W.select;
    }
    for (const auto& W : m_wrappedPrimary) {
        if (W.device && W.device->m_resource)
            W.device->m_resource->requests.setSelection = W.select;
    }

    for (const auto& T : {m_tickTimer, m_frameTimer}) {
        T->cancel();
        g_pEventLoopManager->removeTimer(T);
    }
    if (m_listenSource)
        wl_event_source_remove(m_listenSource);
    if (m_listenFd >= 0) {
        close(m_listenFd);
        unlink(m_socketPath.c_str());
    }
    marks.clear();
}

void CManager::disconnectAll() {
    while (!m_connections.empty()) {
        const auto LAST = std::move(m_connections.back());
        m_connections.pop_back();
    }
}

void CManager::openSocket() {
    m_socketPath = g_pCompositor->m_instancePath + "/.hyprmate.sock";
    sockaddr_un addr{.sun_family = AF_UNIX};
    if (m_socketPath.size() >= sizeof(addr.sun_path))
        throw std::runtime_error("socket path too long");
    strncpy(addr.sun_path, m_socketPath.c_str(), sizeof(addr.sun_path) - 1);
    const auto* ADDR = reinterpret_cast<sockaddr*>(&addr);

    // A second copy of the plugin, loaded from another path, must not take over from the first.
    const int PROBE = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    if (PROBE < 0)
        throw std::runtime_error(std::format("cannot create a socket: {}", strerror(errno)));
    const bool FREE = connect(PROBE, ADDR, sizeof(addr)) != 0 && errno != EAGAIN; // EAGAIN: somebody there, but busy
    close(PROBE);
    if (!FREE)
        throw std::runtime_error("hyprmate is loaded already");
    unlink(m_socketPath.c_str());

    m_listenFd      = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    const auto MASK = umask(0177);
    const bool OK   = m_listenFd >= 0 && bind(m_listenFd, ADDR, sizeof(addr)) == 0 && listen(m_listenFd, SOMAXCONN) == 0;
    const int  ERR  = errno;
    umask(MASK);
    if (!OK) {
        if (m_listenFd >= 0)
            close(m_listenFd);
        throw std::runtime_error(std::format("cannot listen on {}: {}", m_socketPath, strerror(ERR)));
    }

    m_listenSource = wl_event_loop_add_fd(
        g_pCompositor->m_wlEventLoop, m_listenFd, WL_EVENT_READABLE,
        [](int, uint32_t, void* data) {
            guarded([&] { static_cast<CManager*>(data)->accept(); });
            return 0;
        },
        this);
}

void CManager::accept() {
    while (true) {
        const int FD = accept4(m_listenFd, nullptr, nullptr, SOCK_CLOEXEC | SOCK_NONBLOCK);
        if (FD < 0) {
            if (errno == EMFILE || errno == ENFILE || errno == ENOBUFS || errno == ENOMEM) {
                // It would report the waiting connection again and again; look away for a second.
                m_acceptPaused = true;
                wl_event_source_fd_update(m_listenSource, 0);
                wakeTick(1000);
            }
            return;
        }
        ucred     cred{};
        socklen_t len = sizeof(cred);
        if (getsockopt(FD, SOL_SOCKET, SO_PEERCRED, &cred, &len) != 0 || cred.uid != getuid() || m_connections.size() >= MAX_CONNECTIONS) {
            close(FD);
            continue;
        }
        m_connections.push_back(std::make_unique<CConnection>(FD));
    }
}

CAgent* CManager::agentForWorkspace(const PHLWORKSPACE& ws) const {
    if (!ws)
        return nullptr;
    for (auto* A : agents()) {
        if (A->m_ws == ws)
            return A;
    }
    return nullptr;
}

CAgent* CManager::agentOnClient(wl_client* client, const CAgent* except, bool keyboard) const {
    for (auto* A : agents()) {
        if (A != except && (keyboard ? A->m_kb.client : A->m_ptr.client) == client)
            return A;
    }
    return nullptr;
}

CAgent* CManager::agentUsing(wl_client* client) const {
    auto* A = agentOnClient(client, nullptr, true);
    return A ? A : agentOnClient(client, nullptr, false);
}

void CManager::stop() {
    if (m_stopped)
        return;
    m_stopped = true;
    std::ofstream(m_stopPath).flush(); // also for the next time the plugin is loaded in this session
    for (auto* A : agents()) {
        A->cancelAll({"stopped", "the user stopped all agents"});
        A->handBackPointer();
        A->handBackKeyboard();
    }
    for (const auto& C : m_connections)
        C->send("* stopped");
    const bool KEY = std::string_view(m_stopKey.state()) == "active";
    HyprlandAPI::addNotification(handle, "hyprmate: all agents stopped" + (KEY ? std::format(", {} lets them continue", m_stopKey.key()) : ""), CHyprColor(0xffff7a59), 3000);
}

void CManager::resume() {
    if (!m_stopped)
        return;
    m_stopped = false;
    unlink(m_stopPath.c_str());
    for (const auto& C : m_connections)
        C->send("* resumed");
    HyprlandAPI::addNotification(handle, "hyprmate: agents may continue", CHyprColor(0xff43d17c), 3000);
}

void CManager::agentsChanged() {
    for (const auto& C : m_connections) {
        if (C->m_events.contains("agents"))
            C->send("* agents");
    }
}

void CManager::toggle() {
    // The user's own bind for the same key, added later than ours, must not undo it at once.
    if (since(std::exchange(m_lastToggle, Clock::now())) >= 50)
        m_stopped ? resume() : stop();
}

std::string CManager::status() const {
    std::string out = std::format("hyprmate {} ({})\n", HYPRMATE_VERSION, m_stopped ? "stopped" : "running");
    out += std::format("stop key: {} ({})\n", m_stopKey.key(), m_stopKey.state());
    for (const auto* A : agents())
        out += std::format("agent {}: workspace {}{}\n", A->m_name, A->m_ws ? A->m_ws->addressableName() : "-", A->busy() ? ", working" : "");
    return out;
}

void CManager::keepQuiet(const PHLWINDOW& w, bool quiet) {
    auto& flag = w->m_requestSuppression.activateFocusOnly;
    if (quiet && !flag) {
        flag = true;
        m_quiet.insert(w.get());
    } else if (!quiet && m_quiet.erase(w.get()))
        flag = false;
}

// ---------------------------------------------------------------- events for the driver

bool CManager::wants(const CConnection& c, const PHLWORKSPACE& ws, const std::string& event) {
    const bool MINE = c.m_agent && c.m_agent->m_ws == ws;
    if (MINE && (event == "user" || event == "geometry"))
        return true;
    return c.m_events.contains(event) && (MINE || (!c.m_watchWs.empty() && c.m_watchWs == ws->addressableName()));
}

void CManager::emitWindow(const PHLWINDOW& w, const char* what) {
    emit(w->m_workspace, "window",
         std::format(" what={} addr=0x{:x} class={} title={}", what, reinterpret_cast<uintptr_t>(w.get()), encode(w->metadata().appID()),
                     g_pSessionLockManager->isSessionLocked() ? "" : encode(w->metadata().title())));
}

void CManager::emit(const PHLWORKSPACE& ws, const std::string& event, const std::string& payload) {
    if (!ws)
        return;
    for (const auto& C : m_connections) {
        if (wants(*C, ws, event))
            C->send("* " + event + payload);
    }
}

void CManager::dirty(const PHLWORKSPACE& ws) {
    static const std::string EVENT = "dirty";
    if (!ws || std::ranges::none_of(m_connections, [&](const auto& c) { return wants(*c, ws, EVENT); }))
        return;
    const auto NAME = ws->addressableName();
    auto&      last = m_lastDirty[NAME];
    if (since(last) >= 8) {
        last = Clock::now();
        emit(ws, "dirty", "");
    } else if (m_pendingDirty.insert(NAME).second)
        startFrames();
}

void CManager::startFrames() {
    if (!m_frameTimer->armed())
        m_frameTimer->updateTimeout(Ms(8));
}

// Short-lived 120 Hz loop for everything that is in motion: overlay and delayed dirty events.
void CManager::frames() {
    for (const auto& NAME : std::exchange(m_pendingDirty, {})) {
        if (const auto WS = findWorkspace(NAME)) {
            m_lastDirty[NAME] = Clock::now();
            emit(WS, "dirty", "");
        }
    }
    bool more = false;
    for (auto* A : agents()) {
        if (since(A->m_clickAt) < 400) {
            A->animateFrame();
            more = true;
        }
    }
    const auto NOW = Clock::now();
    std::erase_if(marks, [&](const auto& m) {
        const auto LEFT = std::chrono::duration_cast<Ms>(m.until - NOW).count();
        if (LEFT < 300)
            damageMark(m);
        return LEFT <= 0;
    });
    if (more || !m_pendingDirty.empty())
        m_frameTimer->updateTimeout(Ms(8));
    else if (!marks.empty()) {
        // sleep until the first mark starts to fade
        const auto NEXT = std::ranges::min_element(marks, {}, &SMark::until)->until - NOW;
        m_frameTimer->updateTimeout(std::max(Ms(8), std::chrono::duration_cast<Ms>(NEXT) - Ms(300)));
    }
}

// ---------------------------------------------------------------- hidden windows

// tick() only ever runs because something happened: a commit, a window, a workspace, a command.
// While nothing happens the plugin does not wake up at all.
void CManager::wakeTick(int ms) {
    // 60 Hz at most, that is the pace at which hidden windows draw
    const int WAIT = std::max({1, ms, static_cast<int>(16 - std::min<int64_t>(since(m_lastTick), 16))});
    if (!m_tickTimer->armed() || m_tickTimer->leftUs() > WAIT * 1000.F)
        m_tickTimer->updateTimeout(Ms(WAIT));
}

void CManager::rescan() {
    m_rescan = true;
    if (!m_connections.empty())
        wakeTick();
}

void CManager::watchSurface(SP<CWLSurfaceResource> s, const PHLWORKSPACE& ws) {
    auto& w = m_watched[s.get()];
    if (w.surf == s) {
        w.ws = ws;
        return;
    }
    auto* raw = s.get();
    w.surf    = s;
    w.ws      = ws;
    // The client wants to know when its frame is over; for hidden windows tick() tells it.
    w.precommit = s->m_events.precommit.listen([this, raw] {
        const auto IT = m_watched.find(raw);
        if (IT != m_watched.end() && IT->second.ws && !IT->second.ws->visible())
            wakeTick();
    });
    w.commit    = s->m_events.commit.listen([this, raw] {
        const auto IT = m_watched.find(raw);
        if (IT == m_watched.end() || !IT->second.surf || !IT->second.ws)
            return;
        const auto WS = IT->second.ws.lock();
        if (!WS->visible())
            wakeTick();
        // commits that only ask for the next frame change nothing on screen
        const auto& BITS = raw->m_current.updated.bits;
        if (!BITS.buffer && !BITS.damage && !BITS.viewport && !BITS.offset && !BITS.subsurfacePlacement)
            return;
        if (auto* A = agentForWorkspace(WS))
            A->onCommit();
        dirty(WS);
    });
    dirty(ws);
}

void CManager::walkWindow(const PHLWINDOW& w, const PHLWORKSPACE& ws, bool hidden) {
    const auto NOW = Time::steadyNow();
    const auto MON = w->m_monitor.lock();

    if (hidden)
        w->setSuspended(false);

    const auto SURFACE = [&](SP<CWLSurfaceResource> root) {
        if (!root)
            return;
        std::vector<SP<CWLSurfaceResource>> tree;
        root->breadthfirst([](SP<CWLSurfaceResource> s, const Vector2D&, void* data) { static_cast<decltype(tree)*>(data)->push_back(s); }, &tree);
        for (const auto& S : tree) {
            watchSurface(S, ws);
            if (!hidden || !MON)
                continue;
            // Nobody renders this window, so nobody tells it that a frame is over.
            S->m_stateQueue.unlockFirst(LOCK_REASON_FIFO);
            S->m_stateQueue.unlockFirst(LOCK_REASON_TIMER);
            S->presentFeedback(NOW, MON, true);
            if (!S->m_stateQueue.m_queue.empty())
                wakeTick();
        }
    };

    if (!w->wlSurface())
        return;
    SURFACE(w->wlSurface()->resource());
    if (!w->backend().isX11() && w->popupHead()) {
        std::vector<SP<CPopup>> popups;
        w->popupHead()->breadthfirst([](SP<CPopup> p, void* data) { static_cast<decltype(popups)*>(data)->push_back(p); }, &popups);
        for (const auto& P : popups) {
            if (P != w->popupHead() && P->wlSurface()) // also before it is mapped, to see it appear
                SURFACE(P->wlSurface()->resource());
        }
    }
}

void CManager::tick() {
    m_lastTick = Clock::now();

    // connections that died while something was still on the stack
    const auto DEAD = std::ranges::stable_partition(m_connections, [](const auto& c) { return !c->m_dead; });
    {
        const std::vector<std::unique_ptr<CConnection>> GONE(std::make_move_iterator(DEAD.begin()), std::make_move_iterator(DEAD.end()));
        m_connections.erase(DEAD.begin(), DEAD.end());
    }

    if (std::exchange(m_acceptPaused, false))
        wl_event_source_fd_update(m_listenSource, WL_EVENT_READABLE);

    if (m_connections.empty()) {
        m_watched.clear();
        return;
    }

    std::set<PHLWORKSPACE> spaces;
    for (auto* A : agents()) {
        if (!A->m_ws)
            continue;
        spaces.insert(A->m_ws);
        if (const auto GEO = CAgent::geometry(A->m_ws)) {
            A->followMonitor();
            if (*GEO != A->m_lastGeometry) {
                A->m_lastGeometry = *GEO;
                emit(A->m_ws, "geometry", *GEO);
                agentsChanged();
            }
        }
        A->repairPointer();
        A->repairKeyboard();
        if (A->m_humanHere) {
            if (const auto LEFT = std::chrono::duration_cast<Ms>(A->m_humanUntil - m_lastTick).count(); LEFT > 0 || A->busy())
                wakeTick(std::max<int>(LEFT + 1, 50));
            else {
                A->m_humanHere = false;
                emit(A->m_ws, "user", " active=0");
                agentsChanged();
            }
        }
    }
    for (const auto& C : m_connections) {
        if (C->m_watchWs.empty())
            continue;
        const auto WS = findWorkspace(C->m_watchWs);
        if (!WS)
            continue;
        spaces.insert(WS);
        if (const auto GEO = CAgent::geometry(WS); GEO && *GEO != C->m_watchGeometry) {
            C->m_watchGeometry = *GEO;
            C->send("* geometry" + *GEO);
        }
    }

    if (m_rescan) {
        m_rescan = false;
        std::erase_if(m_watched, [&](const auto& w) { return !w.second.surf || !w.second.ws || !spaces.contains(w.second.ws.lock()); });
    }

    for (const auto& W : std::vector(Desktop::windowState()->windows())) {
        if (!validMapped(W) || !W->m_workspace || !spaces.contains(W->m_workspace))
            continue;
        const auto WS = W->m_workspace;
        walkWindow(W, WS, !WS->visible() && !W->isHidden());
        if (W->m_realPosition->isBeingAnimated() || W->m_realSize->isBeingAnimated() || W->presentation().alpha(WINDOW_ALPHA_FADE)->isBeingAnimated()) {
            dirty(WS);
            wakeTick();
        }
    }
}

// ---------------------------------------------------------------- the human

void CManager::onHumanInput(bool keyboard, std::optional<uint32_t> key) {
    const auto FOCUS                                 = keyboard ? g_pSeatManager->m_state.keyboardFocus.lock() : g_pSeatManager->m_state.pointerFocus.lock();
    (keyboard ? m_lastHumanKey : m_lastHumanPointer) = Clock::now();
    m_lastHumanClient                                = FOCUS ? FOCUS->client() : nullptr;

    for (auto* A : agents()) {
        if (!keyboard)
            A->handBackPointer();
        A->handBackKeyboard(key);
    }

    // Is the human working on a workspace that belongs to an agent?
    PHLWINDOW win;
    if (FOCUS) {
        if (const auto HL = CWLSurface::fromResource(FOCUS)) {
            win = CWindow::fromView(HL->view());
            if (!win) {
                if (const auto POPUP = CPopup::fromView(HL->view()))
                    win = POPUP->windowOwner();
            }
        }
    }
    if (win && win->m_workspace && win->m_workspace->visible()) {
        if (auto* A = agentForWorkspace(win->m_workspace))
            A->onHumanActivity();
    }
}

// ---------------------------------------------------------------- menus and drags

// Did the client ask for this because of an agent's input? In doubt it was the one who uses it.
bool CManager::causedByAgent(wl_client* client, uint32_t serial) const {
    if (Seat::isAgentSerial(serial))
        return true;
    return !Seat::humanPointerIn(client) && !Seat::humanKeyboardIn(client) && agentUsing(client);
}

// xdg_popup.grab normally grabs the one seat of the session: the human's mouse would be locked
// to a menu an agent opened. Agents keep their own list instead.
void CManager::wrapPopups() {
    std::erase_if(m_wrappedPopups, [](const auto& w) { return !w.popup; });
    for (const auto& P : PROTO::xdgShell->m_popups) {
        if (!P || !P->m_resource || std::ranges::any_of(m_wrappedPopups, [&](const auto& w) { return w.popup == P; }))
            continue;
        const GrabFn ORIGINAL = P->m_resource->requests.grab;
        m_wrappedPopups.push_back({P, ORIGINAL});
        P->m_resource->requests.grab = [this, ORIGINAL, popup = WP<CXDGPopupResource>(P)](CXdgPopup* r, wl_resource* seat, uint32_t serial) {
            if (causedByAgent(r->client(), serial)) {
                if (auto* A = agentUsing(r->client()); A && popup)
                    A->onPopupGrab(popup.lock());
                return;
            }
            if (ORIGINAL)
                ORIGINAL(r, seat, serial);
        };
    }
}

// Same for drag-and-drop: a drag started by an agent would stick to the human's mouse. And what an
// agent copies must not replace what the human copied.
void CManager::wrapDataDevices(wl_client* client) {
    std::erase_if(m_wrappedDevices, [](const auto& w) { return !w.device; });
    for (const auto& D : PROTO::data->m_devices) {
        if (!D || !D->m_resource || D->client() != client || std::ranges::any_of(m_wrappedDevices, [&](const auto& w) { return w.device == D; }))
            continue;
        auto&      requests = D->m_resource->requests;
        const auto DRAG     = requests.startDrag;
        const auto SELECT   = requests.setSelection;
        m_wrappedDevices.push_back({D, DRAG, SELECT});
        requests.startDrag = [this, DRAG](CWlDataDevice* r, wl_resource* source, wl_resource* origin, wl_resource* icon, uint32_t serial) {
            if (causedByAgent(r->client(), serial)) {
                if (const auto S = source ? CWLDataSourceResource::fromResource(source) : nullptr)
                    S->cancelled();
                return;
            }
            if (DRAG)
                DRAG(r, source, origin, icon, serial);
        };
        requests.setSelection = [this, SELECT](CWlDataDevice* r, wl_resource* source, uint32_t serial) {
            if (causedByAgent(r->client(), serial)) {
                if (auto* A = agentUsing(r->client()))
                    A->setSelection(source ? CWLDataSourceResource::fromResource(source) : nullptr);
            } else if (SELECT)
                SELECT(r, source, serial);
        };
    }

    // What an agent marks must not end up under the human's middle button. Agents have ctrl+c.
    std::erase_if(m_wrappedPrimary, [](const auto& w) { return !w.device; });
    for (const auto& D : PROTO::primarySelection->m_devices) {
        if (!D || !D->m_resource || D->client() != client || std::ranges::any_of(m_wrappedPrimary, [&](const auto& w) { return w.device == D; }))
            continue;
        const auto SELECT = D->m_resource->requests.setSelection;
        m_wrappedPrimary.push_back({D, SELECT});
        D->m_resource->requests.setSelection = [this, SELECT](CZwpPrimarySelectionDeviceV1* r, wl_resource* source, uint32_t serial) {
            if (!causedByAgent(r->client(), serial) && SELECT)
                SELECT(r, source, serial);
        };
    }
}

// ---------------------------------------------------------------- overlay

void CManager::render(const Event::SRenderStageEvent& e) {
    if (e.stage != RENDER_POST_WINDOWS || !e.monitor || !e.context || e.context->get().m_renderingCapture || e.context->get().m_renderingSnapshot)
        return;
    if (config.showCursor->value()) {
        for (auto* A : agents()) {
            if (A->m_hasPos && A->workspaceVisible() && A->m_ws->m_monitor == e.monitor)
                renderAgent(*A, e.monitor, *e.context);
        }
    }
    for (auto& M : marks)
        renderMark(M, e.monitor, *e.context);
}
