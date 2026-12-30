#include "connection.hpp"
#include "manager.hpp"

#include <format>
#include <sstream>
#include <sys/socket.h>
#include <unistd.h>

using namespace Hyprmate;

constexpr size_t MAX_LINE = 1024 * 1024, MAX_OUT = 8 * 1024 * 1024, MAX_ARGS = 16;

CConnection::CConnection(int fd) : m_fd(fd) {
    m_source = wl_event_loop_add_fd(
        g_pCompositor->m_wlEventLoop, fd, WL_EVENT_READABLE,
        [](int, uint32_t mask, void* data) {
            auto* self = static_cast<CConnection*>(data);
            guarded([&] {
                if (mask & WL_EVENT_WRITABLE)
                    self->flush();
                if (mask & (WL_EVENT_READABLE | WL_EVENT_HANGUP | WL_EVENT_ERROR))
                    self->onReadable();
            });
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
    if (m_out.size() > MAX_OUT) {
        m_dead = true;
        manager->wakeTick();
    } else if (IDLE)
        flush();
}

void CConnection::flush() {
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
    if (m_source && m_out.empty() == m_wantsWrite) {
        m_wantsWrite = !m_wantsWrite;
        wl_event_source_fd_update(m_source, WL_EVENT_READABLE | (m_wantsWrite ? WL_EVENT_WRITABLE : 0));
    }
    if (m_dead)
        manager->wakeTick();
}

void CConnection::onReadable() {
    // One piece per turn of the event loop: a client that sends without end must not stop the session.
    char       buf[65536];
    const auto N = recv(m_fd, buf, sizeof(buf), MSG_DONTWAIT);
    if (N < 0 && (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK))
        return;
    if (N <= 0)
        m_dead = true;
    else {
        m_in.append(buf, N);
        size_t start = 0;
        for (size_t nl; !m_dead && (nl = m_in.find('\n', start)) != std::string::npos; start = nl + 1)
            handleLine(m_in.substr(start, nl - start));
        m_in.erase(0, start);
        if (m_in.size() > MAX_LINE)
            m_dead = true;
    }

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
            if (args.size() >= MAX_ARGS)
                throw SError{"proto", "too many arguments"};
            args[kv.substr(0, EQ)] = decode(kv.substr(EQ + 1));
        }
        command(id, cmd, std::move(args));
    } catch (const SError& e) { send(std::format("{} err code={} msg={}", id, e.code, encode(e.msg))); } catch (const std::exception& e) {
        send(std::format("{} err code=failed msg={}", id, encode(e.what())));
    }
}

void CConnection::command(uint64_t id, const std::string& cmd, Args args) {
    static const std::vector<uint32_t> PALETTE = {0xff7a59, 0x3ec6ff, 0x9b7bff, 0x43d17c, 0xffc23d, 0xff6fb5};

    if (cmd == "hello") {
        if (m_agent)
            throw SError{"proto", "already said hello"};
        if (args.contains("proto") && args["proto"] != "1")
            throw SError{"proto", "this plugin speaks version 1 of the protocol"};
        std::string name = args.contains("name") && !args["name"].empty() ? shorten(args["name"], 40) : "agent";
        std::ranges::replace_if(name, [](unsigned char c) { return std::iscntrl(c); }, ' '); // it is shown in terminals
        auto       ALL   = manager->agents();
        const auto TAKEN = [&](const std::string& n) { return std::ranges::any_of(ALL, [&](const auto* a) { return a->m_name == n; }); };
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
        send(std::format("{} ok proto=1 version={} name={} color={:06x} stopped={}", id, HYPRMATE_VERSION, encode(name), rgb, manager->m_stopped ? 1 : 0));
        manager->agentsChanged();
        return;
    }
    if (cmd == "status") {
        for (const auto* A : manager->agents()) {
            const auto BOX = A->monitorBox();
            const auto M   = A->m_ws ? A->m_ws->m_monitor.lock() : nullptr;
            send(std::format("{} + name={} color={:06x} ws={} monitor={} x={} y={} paused={} busy={}", id, encode(A->m_name), A->m_color.getAsHex() & 0xffffff,
                             A->m_ws ? encode(A->m_ws->addressableName()) : "", M ? encode(M->m_name) : "", num(A->m_pos.x - BOX.x), num(A->m_pos.y - BOX.y),
                             A->m_humanHere ? 1 : 0, A->busy() ? 1 : 0));
        }
        send(std::format("{} ok stopped={} stop_key={} stop_key_state={}", id, manager->m_stopped ? 1 : 0, encode(manager->m_stopKey.key()), manager->m_stopKey.state()));
        return;
    }
    if (cmd == "watch") {
        const auto WS = CManager::findWorkspace(args["ws"]);
        if (!WS)
            throw SError{"noworkspace", "no such workspace"};
        m_watchWs       = WS->addressableName();
        m_events        = {"dirty", "cursor", "window"};
        m_watchGeometry = CAgent::geometry(WS).value_or("");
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
