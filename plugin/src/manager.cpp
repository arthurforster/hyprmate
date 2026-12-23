#include "manager.hpp"
#include "keymap.hpp"
#include "seat.hpp"

#include <filesystem>
#include <format>
#include <fstream>
#include <iterator>
#include <ranges>
#include <sstream>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <hyprland/src/desktop/view/WLSurface.hpp>
#include <hyprland/src/managers/fullscreen/FullscreenController.hpp>
#include <hyprland/src/state/MonitorState.hpp>
#include <hyprland/src/state/workspace/Resolver.hpp>
#include <hyprland/src/state/workspace/State.hpp>

using namespace HP;
using namespace Desktop::View;

// ---------------------------------------------------------------- connection

static std::string decode(const std::string& s) {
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

CConnection::CConnection(int fd) : m_fd(fd) {
    m_source = wl_event_loop_add_fd(
        g_pCompositor->m_wlEventLoop, fd, WL_EVENT_READABLE,
        [](int, uint32_t mask, void* data) {
            auto* self = static_cast<CConnection*>(data);
            if (mask & WL_EVENT_WRITABLE)
                self->flush();
            if (mask & (WL_EVENT_READABLE | WL_EVENT_HANGUP | WL_EVENT_ERROR))
                self->onReadable();
            return 0;
        },
        this);
}

CConnection::~CConnection() {
    m_agent.reset();
    if (m_source)
        wl_event_source_remove(m_source);
    close(m_fd);
}

void CConnection::send(const std::string& line) {
    if (m_dead)
        return;
    const bool IDLE = m_out.empty();
    m_out += line;
    m_out += '\n';
    if (m_out.size() > 8 * 1024 * 1024)
        m_dead = true;
    if (IDLE)
        flush();
}

bool CConnection::flush() {
    while (!m_out.empty()) {
        const auto N = ::send(m_fd, m_out.data(), m_out.size(), MSG_NOSIGNAL | MSG_DONTWAIT);
        if (N > 0) {
            m_out.erase(0, N);
            continue;
        }
        if (N < 0 && errno == EINTR)
            continue;
        if (N < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
            break;
        m_dead = true;
        break;
    }
    if (m_source)
        wl_event_source_fd_update(m_source, WL_EVENT_READABLE | (m_out.empty() ? 0 : WL_EVENT_WRITABLE));
    if (m_dead)
        manager->wakeTick();
    return !m_dead;
}

void CConnection::onReadable() {
    char buf[16384];
    while (!m_dead) {
        const auto N = recv(m_fd, buf, sizeof(buf), MSG_DONTWAIT);
        if (N > 0) {
            m_in.append(buf, N);
            if (m_in.size() > 4 * 1024 * 1024)
                m_dead = true;
            continue;
        }
        if (N < 0 && errno == EINTR)
            continue;
        if (N < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
            break;
        m_dead = true;
    }
    size_t start = 0;
    for (size_t nl; !m_dead && (nl = m_in.find('\n', start)) != std::string::npos; start = nl + 1)
        handleLine(m_in.substr(start, nl - start));
    m_in.erase(0, start);

    if (m_dead) {
        // Stop reacting right away; the object itself goes with the next tick.
        wl_event_source_remove(m_source);
        m_source = nullptr;
        m_agent.reset();
        manager->wakeTick();
    }
}

void CConnection::handleLine(const std::string& line) {
    std::stringstream ss(line);
    std::string       idStr, cmd;
    if (!(ss >> idStr))
        return;
    uint64_t id = 0;
    if (std::ranges::all_of(idStr, [](unsigned char c) { return std::isdigit(c); }) && idStr.size() < 19)
        id = std::stoull(idStr);
    else {
        send("0 err code=proto msg=" + encode("a line starts with a decimal id"));
        return;
    }
    try {
        if (!(ss >> cmd))
            throw SError{"proto", "missing command"};
        Args args;
        for (std::string kv; ss >> kv;) {
            const auto EQ = kv.find('=');
            if (EQ == std::string::npos)
                throw SError{"proto", "arguments look like key=value"};
            args[kv.substr(0, EQ)] = decode(kv.substr(EQ + 1));
        }
        command(id, cmd, std::move(args));
    } catch (const SError& e) { send(std::format("{} err code={} msg={}", id, e.code, encode(e.msg))); }
}

static PHLWORKSPACE findWorkspace(const std::string& sel) {
    const auto TARGET = State::Workspace::resolver()->getWorkspaceTargetFromString(sel);
    return TARGET.valid() ? State::Workspace::state()->find(TARGET) : nullptr;
}

void CConnection::command(uint64_t id, const std::string& cmd, Args args) {
    static const std::vector<uint32_t> PALETTE = {0xff7a59, 0x3ec6ff, 0x9b7bff, 0x43d17c, 0xffc23d, 0xff6fb5};

    if (cmd == "hello") {
        if (m_agent)
            throw SError{"proto", "already said hello"};
        std::string name = args.contains("name") && !args["name"].empty() ? args["name"].substr(0, 40) : "agent";
        const auto  ALL  = manager->agents();
        const auto  TAKEN = [&](const std::string& n) { return std::ranges::any_of(ALL, [&](const auto* a) { return a->m_name == n; }); };
        if (TAKEN(name)) {
            int i = 2;
            while (TAKEN(std::format("{} {}", name, i)))
                ++i;
            name = std::format("{} {}", name, i);
        }
        uint32_t rgb = 0;
        if (args.contains("color")) {
            try {
                rgb = std::stoul(args["color"], nullptr, 16) & 0xffffff;
            } catch (const std::exception&) { throw SError{"proto", "color must look like ff7a59"}; }
        } else {
            for (const auto C : PALETTE) {
                rgb = C;
                if (!std::ranges::any_of(ALL, [&](const auto* a) { return (a->m_color.getAsHex() & 0xffffff) == C; }))
                    break;
            }
        }
        m_agent = std::make_unique<CAgent>(this, name, CHyprColor(0xff000000ull | rgb));
        send(std::format("{} ok proto=1 version={} name={} color={:06x}", id, HYPRPOINTER_VERSION, encode(name), rgb));
        return;
    }
    if (cmd == "status") {
        for (const auto* A : manager->agents()) {
            const auto BOX = A->monitorBox();
            const auto M   = A->m_ws ? A->m_ws->m_monitor.lock() : nullptr;
            send(std::format("{} + name={} color={:06x} ws={} monitor={} x={} y={} paused={} busy={}", id, encode(A->m_name), A->m_color.getAsHex() & 0xffffff,
                             A->m_ws ? encode(A->m_ws->addressableName()) : "", M ? encode(M->m_name) : "", num(A->m_pos.x - BOX.x), num(A->m_pos.y - BOX.y), A->m_humanHere ? 1 : 0,
                             A->busy() ? 1 : 0));
        }
        send(std::format("{} ok stopped={}", id, manager->m_stopped ? 1 : 0));
        return;
    }
    if (cmd == "watch") {
        const auto WS = findWorkspace(args["ws"]);
        if (!WS)
            throw SError{"noworkspace", "no such workspace"};
        m_watchWs = WS->addressableName();
        m_events  = {"dirty", "cursor", "window"};
        send(std::format("{} ok ws={}", id, encode(m_watchWs)));
        manager->rescan();
        for (const auto* A : manager->agents()) {
            if (A->m_ws == WS && A->m_hasPos) {
                const auto REL = A->m_pos - A->monitorBox().pos();
                send(std::format("* cursor x={} y={} pressed=0 name={} color={:06x}", num(REL.x), num(REL.y), encode(A->m_name), A->m_color.getAsHex() & 0xffffff));
            }
        }
        return;
    }
    if (cmd == "stop" || cmd == "resume") {
        send(std::format("{} ok", id));
        cmd == "stop" ? manager->stop() : manager->resume();
        return;
    }
    if (cmd == "subscribe") {
        std::stringstream ss(args["events"]);
        m_events.clear();
        for (std::string e; std::getline(ss, e, ',');)
            m_events.insert(e);
        send(std::format("{} ok", id));
        return;
    }
    if (!m_agent)
        throw SError{"proto", "say hello first"};
    if (cmd == "cancel") {
        m_agent->cancelAll({"cancelled", "cancelled"});
        send(std::format("{} ok", id));
        return;
    }
    m_agent->submit(id, cmd, std::move(args));
}

// ---------------------------------------------------------------- manager

CManager::CManager() {
    m_tickTimer  = makeShared<CEventLoopTimer>(std::nullopt, [this](SP<CEventLoopTimer>, void*) { tick(); }, nullptr);
    m_frameTimer = makeShared<CEventLoopTimer>(std::nullopt, [this](SP<CEventLoopTimer>, void*) { frames(); }, nullptr);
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
        if (w->m_workspace) {
            emit(w->m_workspace, "window",
                 std::format(" what=close addr=0x{:x} class={} title={}", reinterpret_cast<uintptr_t>(w.get()), encode(w->metadata().appID()), encode(w->metadata().title())));
            dirty(w->m_workspace);
        }
        for (auto* A : agents())
            A->onWindowClosed(w);
        rescan();
    }));
    m_listeners.push_back(E.window.moveToWorkspace.listen([this](PHLWINDOW w, PHLWORKSPACE ws) {
        w->m_requestSuppression.activateFocusOnly = agentForWorkspace(ws) != nullptr;
        dirty(ws);
        rescan();
    }));
    m_listeners.push_back(E.view.create.listen([this](PHLVIEW) {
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
    m_listeners.push_back(E.config.reloaded.listen([this] { rescan(); }));
    m_listeners.push_back(E.render.stage.listen([this](const Event::SRenderStageEvent& e) { render(e); }));

    openSocket();
}

CManager::~CManager() {
    m_listeners.clear();
    m_ptrFocusListener.reset();
    m_kbFocusListener.reset();
    m_connections.clear();
    m_watched.clear();

    for (const auto& W : m_wrappedPopups) {
        if (W.popup && W.popup->m_resource)
            W.popup->m_resource->requests.grab = W.original;
    }
    for (const auto& W : m_wrappedDevices) {
        if (W.device && W.device->m_resource)
            W.device->m_resource->requests.startDrag = W.original;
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

void CManager::openSocket() {
    m_socketPath = g_pCompositor->m_instancePath + "/.hyprpointer.sock";
    sockaddr_un addr{.sun_family = AF_UNIX};
    if (m_socketPath.size() >= sizeof(addr.sun_path))
        throw std::runtime_error("socket path too long");
    strncpy(addr.sun_path, m_socketPath.c_str(), sizeof(addr.sun_path) - 1);
    unlink(m_socketPath.c_str());

    m_listenFd      = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    const auto MASK = umask(0177);
    const bool OK   = m_listenFd >= 0 && bind(m_listenFd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0 && listen(m_listenFd, 16) == 0;
    umask(MASK);
    if (!OK)
        throw std::runtime_error(std::format("cannot listen on {}: {}", m_socketPath, strerror(errno)));

    m_listenSource = wl_event_loop_add_fd(
        g_pCompositor->m_wlEventLoop, m_listenFd, WL_EVENT_READABLE,
        [](int, uint32_t, void* data) {
            static_cast<CManager*>(data)->accept();
            return 0;
        },
        this);
}

void CManager::accept() {
    while (true) {
        const int FD = accept4(m_listenFd, nullptr, nullptr, SOCK_CLOEXEC | SOCK_NONBLOCK);
        if (FD < 0)
            return;
        ucred     cred{};
        socklen_t len = sizeof(cred);
        if (getsockopt(FD, SOL_SOCKET, SO_PEERCRED, &cred, &len) != 0 || cred.uid != getuid()) {
            close(FD);
            continue;
        }
        m_connections.push_back(std::make_unique<CConnection>(FD));
    }
}

std::vector<CAgent*> CManager::agents() const {
    std::vector<CAgent*> out;
    for (const auto& C : m_connections) {
        if (C->m_agent)
            out.push_back(C->m_agent.get());
    }
    return out;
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

void CManager::stop() {
    if (m_stopped)
        return;
    m_stopped = true;
    for (auto* A : agents()) {
        A->cancelAll({"stopped", "the user stopped all agents"});
        A->handBackPointer();
        A->handBackKeyboard();
    }
    for (const auto& C : m_connections)
        C->send("* stopped");
    HyprlandAPI::addNotification(handle, "hyprpointer: all agents stopped", CHyprColor(0xffff7a59), 3000);
}

void CManager::resume() {
    if (!m_stopped)
        return;
    m_stopped = false;
    for (const auto& C : m_connections)
        C->send("* resumed");
    HyprlandAPI::addNotification(handle, "hyprpointer: agents may continue", CHyprColor(0xff43d17c), 3000);
}

std::string CManager::status() const {
    std::string out = std::format("hyprpointer {} ({})\n", HYPRPOINTER_VERSION, m_stopped ? "stopped" : "running");
    for (const auto* A : agents())
        out += std::format("agent {}: workspace {}{}\n", A->m_name, A->m_ws ? A->m_ws->addressableName() : "-", A->busy() ? ", working" : "");
    return out;
}

// ---------------------------------------------------------------- events for the driver

void CManager::emit(const PHLWORKSPACE& ws, const std::string& event, const std::string& payload) {
    if (!ws)
        return;
    const bool ALWAYS = event == "user" || event == "geometry";
    for (const auto& C : m_connections) {
        const bool MINE = C->m_agent && C->m_agent->m_ws == ws;
        if ((MINE && ALWAYS) || (C->m_events.contains(event) && (MINE || (!C->m_watchWs.empty() && C->m_watchWs == ws->addressableName()))))
            C->send("* " + event + payload);
    }
}

void CManager::dirty(const PHLWORKSPACE& ws) {
    if (!ws)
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
            g_pHyprRenderer->damageBox(m.texBox);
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
    std::erase_if(m_connections, [](const auto& c) { return c->m_dead; });

    std::set<PHLWORKSPACE> spaces;
    for (auto* A : agents()) {
        if (!A->m_ws)
            continue;
        spaces.insert(A->m_ws);
        if (const auto GEO = A->geometry(); GEO != A->m_lastGeometry) {
            if (!A->m_lastGeometry.empty())
                emit(A->m_ws, "geometry", GEO);
            A->m_lastGeometry = GEO;
        }
        A->repairKeyboard();
        if (A->m_humanHere) {
            if (const auto LEFT = std::chrono::duration_cast<Ms>(A->m_humanUntil - m_lastTick).count(); LEFT > 0 || A->busy())
                wakeTick(std::max<int>(LEFT + 1, 50));
            else {
                A->m_humanHere = false;
                emit(A->m_ws, "user", " active=0");
            }
        }
    }
    for (const auto& C : m_connections) {
        if (C->m_watchWs.empty())
            continue;
        if (const auto WS = findWorkspace(C->m_watchWs))
            spaces.insert(WS);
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
    const auto FOCUS = keyboard ? g_pSeatManager->m_state.keyboardFocus.lock() : g_pSeatManager->m_state.pointerFocus.lock();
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

// ---------------------------------------------------------------- windows of agents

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

// Which agent caused this window? `full`: class and parent are known already.
CAgent* CManager::adopter(const PHLWINDOW& w, bool full) const {
    const auto PID = w->backend().pid();
    for (auto* A : agents()) {
        if (A->m_ws && descendsFrom(PID, A->m_pids))
            return A;
    }

    if (full) {
        if (const auto PARENT = w->backend().parent()) {
            if (auto* A = agentForWorkspace(PARENT->m_workspace); A && PARENT != Desktop::focusState()->window())
                return A;
        }
    }

    // A program that runs already opened another window: the one who used it last did it.
    const auto SURF   = w->backend().surface();
    const auto CLIENT = SURF ? SURF->client() : nullptr;
    const bool HUMAN  = CLIENT && m_lastHumanClient == CLIENT && since(std::max(m_lastHumanKey, m_lastHumanPointer)) < 1500;
    CAgent*    best   = nullptr;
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
        const bool NAMED = !cls.empty() && (cls.contains(A->m_spawnStem) || A->m_spawnStem.contains(cls) || (SHORT.size() >= 4 && cls.contains(SHORT)));
        if (NAMED || AGO < 6000)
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
        w->m_requestSuppression.activateFocusOnly = true;
    if (m_adopted.erase(w.get())) {
        // The map handler looked at the human's workspace; a fullscreen window there hides us.
        if (!Fullscreen::controller()->hasFullscreen(w->m_workspace)) {
            w->presentation().alpha(WINDOW_ALPHA_FULLSCREEN)->setValueAndWarp(1.F);
            w->updateFullscreenInputState();
        }
        if (A && !w->backend().traits().overrideRedirect)
            A->m_kbWin = w;
    }
    if (w->m_workspace) {
        emit(w->m_workspace, "window",
             std::format(" what=open addr=0x{:x} class={} title={}", reinterpret_cast<uintptr_t>(w.get()), encode(w->metadata().appID()), encode(w->metadata().title())));
        dirty(w->m_workspace);
    }
    rescan();
}

// ---------------------------------------------------------------- menus and drags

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
            if (Seat::isAgentSerial(serial)) {
                auto* A = agentOnClient(r->client(), nullptr, true);
                if (!A)
                    A = agentOnClient(r->client(), nullptr, false);
                if (A && popup)
                    A->onPopupGrab(popup.lock());
                return;
            }
            if (ORIGINAL)
                ORIGINAL(r, seat, serial);
        };
    }
}

// Same for drag-and-drop: a drag started by an agent would stick to the human's mouse.
void CManager::wrapDataDevices(wl_client* client) {
    std::erase_if(m_wrappedDevices, [](const auto& w) { return !w.device; });
    for (const auto& D : PROTO::data->m_devices) {
        if (!D || !D->m_resource || D->client() != client || std::ranges::any_of(m_wrappedDevices, [&](const auto& w) { return w.device == D; }))
            continue;
        const DragFn ORIGINAL = D->m_resource->requests.startDrag;
        m_wrappedDevices.push_back({D, ORIGINAL});
        D->m_resource->requests.startDrag = [ORIGINAL](CWlDataDevice* r, wl_resource* source, wl_resource* origin, wl_resource* icon, uint32_t serial) {
            if (Seat::isAgentSerial(serial)) {
                if (const auto S = source ? CWLDataSourceResource::fromResource(source) : nullptr)
                    S->cancelled();
                return;
            }
            if (ORIGINAL)
                ORIGINAL(r, source, origin, icon, serial);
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
