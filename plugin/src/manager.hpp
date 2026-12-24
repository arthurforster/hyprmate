#pragma once

#include "connection.hpp"
#include "stopkey.hpp"

namespace Hyprmate {
    class CManager {
      public:
        CManager();
        ~CManager();

        // Connections come and go between events only, so callers may do anything while they walk.
        auto agents() const {
            return m_connections | std::views::transform([](const auto& c) { return c->m_agent.get(); }) | std::views::filter([](const auto* a) { return a != nullptr; });
        }
        CAgent*             agentForWorkspace(const PHLWORKSPACE& ws) const;
        CAgent*             agentOnClient(wl_client* client, const CAgent* except, bool keyboard) const;
        CAgent*             agentUsing(wl_client* client) const; // keyboard or pointer

        static PHLWORKSPACE findWorkspace(const std::string& selector);

        // A window on an agent's workspace that asks for attention must not take the human there.
        // Leaves windows alone for which the user has a rule that does the same.
        void        keepQuiet(const PHLWINDOW& w, bool quiet);

        void        disconnectAll(); // before the manager goes away, agents need it
        void        stop();
        void        resume();
        void        toggle();
        std::string status() const;
        bool        m_stopped = false;
        CStopKey    m_stopKey{[this] { toggle(); }};

        // event for everybody interested in this workspace
        void              emit(const PHLWORKSPACE& ws, const std::string& event, const std::string& payload);
        void              emitWindow(const PHLWINDOW& w, const char* what);
        void              agentsChanged(); // something that the reply to `status` shows, except pointers and `busy`
        void              dirty(const PHLWORKSPACE& ws);
        void              wakeTick(int ms = 0);
        void              startFrames();
        void              wrapDataDevices(wl_client* client);
        void              rescan();

        Clock::time_point m_lastHumanKey, m_lastHumanPointer;
        wl_client*        m_lastHumanClient = nullptr;

      private:
        void                                      openSocket();
        void                                      accept();
        static bool                               wants(const CConnection& c, const PHLWORKSPACE& ws, const std::string& event);
        void                                      tick();
        void                                      frames();
        void                                      walkWindow(const PHLWINDOW& w, const PHLWORKSPACE& ws, bool hidden);
        void                                      watchSurface(SP<CWLSurfaceResource> s, const PHLWORKSPACE& ws);
        void                                      onHumanInput(bool keyboard, std::optional<uint32_t> key);
        void                                      onWindowCreate(PHLWINDOW w);
        void                                      onWindowOpenEarly(PHLWINDOW w);
        void                                      onWindowOpenLate(PHLWINDOW w);
        void                                      wrapPopups();
        bool                                      causedByAgent(wl_client* client, uint32_t serial) const;
        void                                      render(const Event::SRenderStageEvent& e);
        CAgent*                                   adopter(const PHLWINDOW& w, bool full) const;
        static bool                               usesLauncher(const std::string& command);

        std::vector<std::unique_ptr<CConnection>> m_connections;
        int                                       m_listenFd     = -1;
        wl_event_source*                          m_listenSource = nullptr;
        bool                                      m_acceptPaused = false;
        bool                                      m_rescan       = false; // surfaces came or went; look at the next tick
        std::string                               m_socketPath, m_stopPath;
        SP<CEventLoopTimer>                       m_tickTimer, m_frameTimer;
        Clock::time_point                         m_lastTick, m_lastToggle;

        struct SWatched {
            WP<CWLSurfaceResource> surf;
            PHLWORKSPACEREF        ws;
            CHyprSignalListener    precommit, commit;
        };
        std::unordered_map<CWLSurfaceResource*, SWatched> m_watched;
        std::map<std::string, Clock::time_point>          m_lastDirty;
        std::set<std::string>                             m_pendingDirty;

        // request handlers we replaced; must be restored before the plugin's code goes away
        using GrabFn = std::function<void(CXdgPopup*, wl_resource*, uint32_t)>;
        struct SWrappedPopup {
            WP<CXDGPopupResource> popup;
            GrabFn                original;
        };
        struct SWrappedDevice {
            WP<CWLDataDeviceResource>                                                               device;
            std::function<void(CWlDataDevice*, wl_resource*, wl_resource*, wl_resource*, uint32_t)> drag;
            std::function<void(CWlDataDevice*, wl_resource*, uint32_t)>                             select;
        };
        struct SWrappedPrimary {
            WP<CPrimarySelectionDevice>                                                device;
            std::function<void(CZwpPrimarySelectionDeviceV1*, wl_resource*, uint32_t)> select;
        };
        std::vector<SWrappedPopup>        m_wrappedPopups;
        std::vector<SWrappedDevice>       m_wrappedDevices;
        std::vector<SWrappedPrimary>      m_wrappedPrimary;
        std::set<Desktop::View::CWindow*> m_adopted, m_quiet;

        std::vector<CHyprSignalListener>  m_listeners;
        CHyprSignalListener               m_ptrFocusListener, m_kbFocusListener;
    };

    inline std::unique_ptr<CManager> manager;
    inline std::vector<SMark>        marks;

    // overlay.cpp
    void renderAgent(CAgent& a, PHLMONITOR mon, Render::CRenderContext& ctx);
    void clearTextures();
    void damageMark(const SMark& m);
    void renderMark(SMark& m, PHLMONITOR mon, Render::CRenderContext& ctx);
}
