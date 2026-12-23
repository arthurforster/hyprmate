#pragma once

#include "agent.hpp"

struct wl_event_source;

namespace Hyprmate {
    // A connected socket. Becomes an agent with `hello`, or a read-only observer with `watch`.
    class CConnection : public IPeer {
      public:
        CConnection(int fd);
        ~CConnection() override;

        void                    send(const std::string& line) override;
        void                    onReadable();
        void                    flush();
        void                    handleLine(const std::string& line);

        std::unique_ptr<CAgent> m_agent;
        std::set<std::string>   m_events;
        std::string             m_watchWs, m_watchGeometry;
        bool                    m_dead = false;

      private:
        void             command(uint64_t id, const std::string& cmd, Args args);

        int              m_fd         = -1;
        wl_event_source* m_source     = nullptr;
        bool             m_wantsWrite = false;
        std::string      m_in, m_out;
    };
}
