#pragma once

#include "agent.hpp"

struct wl_event_source;

namespace Offhand {
    // A connected socket. Becomes an agent with `hello`, or a read-only observer with `watch`.
    class CConnection : public IPeer {
      public:
        CConnection(int fd);
        ~CConnection() override;

        void                    send(const std::string& line) override;
        void                    onReadable();
        bool                    flush(); // false: connection is dead
        void                    handleLine(const std::string& line);

        std::unique_ptr<CAgent> m_agent;
        std::set<std::string>   m_events;
        std::string             m_watchWs;
        bool                    m_dead = false;

      private:
        void             command(uint64_t id, const std::string& cmd, Args args);

        int              m_fd     = -1;
        wl_event_source* m_source = nullptr;
        std::string      m_in, m_out;
    };

    class CManager {
      public:
        CManager();
        ~CManager();

        std::vector<CAgent*> agents() const;
        CAgent*              agentForWorkspace(const PHLWORKSPACE& ws) const;
        CAgent*              agentOnClient(wl_client* client, const CAgent* except, bool keyboard) const;

        void                 stop();
        void                 resume();
        std::string          status() const;
        bool                 m_stopped = false;
        bool                 m_rescan  = false; // surfaces came or went; look at the next tick

        // event for everybody interested in this workspace
        void              emit(const PHLWORKSPACE& ws, const std::string& event, const std::string& payload);
        void              dirty(const PHLWORKSPACE& ws);
        void              wakeTick(int ms = 0);
        void              startFrames();
        void              wrapDataDevices(wl_client* client);
        void              rescan();

        Clock::time_point m_lastHumanKey, m_lastHumanPointer;
        wl_client*        m_lastHumanClient = nullptr;

        void              accept();

      private:
        void openSocket();
        void tick();
        void frames();
        void walkWindow(const PHLWINDOW& w, const PHLWORKSPACE& ws, bool hidden);
        void watchSurface(SP<CWLSurfaceResource> s, const PHLWORKSPACE& ws);
        void onHumanInput(bool keyboard, std::optional<uint32_t> key);
        void onWindowCreate(PHLWINDOW w);
        void onWindowOpenEarly(PHLWINDOW w);
        void onWindowOpenLate(PHLWINDOW w);
        void wrapPopups();
        void render(const Event::SRenderStageEvent& e);
        CAgent*                                   adopter(const PHLWINDOW& w, bool full) const;

        std::vector<std::unique_ptr<CConnection>> m_connections;
        int                                       m_listenFd     = -1;
        wl_event_source*                          m_listenSource = nullptr;
        std::string                               m_socketPath;
        SP<CEventLoopTimer>                       m_tickTimer, m_frameTimer;
        Clock::time_point                         m_lastTick;

        struct SWatched {
            WP<CWLSurfaceResource> surf;
            PHLWORKSPACEREF        ws;
            CHyprSignalListener    precommit, commit;
        };
        std::unordered_map<CWLSurfaceResource*, SWatched> m_watched;
        std::map<std::string, Clock::time_point>          m_lastDirty;
        std::set<std::string>                             m_pendingDirty;

        // request handlers we replaced; must be restored before the plugin's code goes away
        using GrabFn  = std::function<void(CXdgPopup*, wl_resource*, uint32_t)>;
        using DragFn  = std::function<void(CWlDataDevice*, wl_resource*, wl_resource*, wl_resource*, uint32_t)>;
        struct SWrappedPopup {
            WP<CXDGPopupResource> popup;
            GrabFn                original;
        };
        struct SWrappedDevice {
            WP<CWLDataDeviceResource> device;
            DragFn                    original;
        };
        std::vector<SWrappedPopup>       m_wrappedPopups;
        std::vector<SWrappedDevice>      m_wrappedDevices;
        std::set<Desktop::View::CWindow*> m_adopted;

        std::vector<CHyprSignalListener> m_listeners;
        CHyprSignalListener              m_ptrFocusListener, m_kbFocusListener;
    };

    inline std::unique_ptr<CManager> manager;
    inline std::vector<SMark>        marks;

    // overlay.cpp
    void renderAgent(CAgent& a, PHLMONITOR mon, Render::CRenderContext& ctx);
    void clearTextures();
    void renderMark(SMark& m, PHLMONITOR mon, Render::CRenderContext& ctx);
}
