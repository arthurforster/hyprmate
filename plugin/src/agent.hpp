#pragma once

#include "args.hpp"
#include "clip.hpp"
#include "task.hpp"

namespace Hyprmate {
    // Where an agent writes replies and events. Implemented by a socket connection.
    class IPeer {
      public:
        virtual ~IPeer()                           = default;
        virtual void send(const std::string& line) = 0;
    };

    struct SMark {
        PHLWORKSPACEREF      ws;
        CBox                 box; // logical, relative to the monitor
        std::string          text, shape;
        CHyprColor           color;
        Clock::time_point    until;
        SP<Render::ITexture> tex;
        CBox                 texBox; // same
        float                texScale = 0;
    };

    class CAgent {
      public:
        CAgent(IPeer* peer, std::string name, CHyprColor color);
        ~CAgent();
        CAgent(const CAgent&) = delete;

        // queues a command; the reply goes to the peer
        void submit(uint64_t id, const std::string& cmd, Args args);
        void cancelAll(const SError& why);
        bool busy() const;

        void release(); // workspace, focus, buttons
        // The values of the `claim` reply; nothing while the workspace has no monitor.
        static std::optional<std::string> geometry(const PHLWORKSPACE& ws);
        void                              followMonitor();
        CBox                              monitorBox() const;
        bool                              ownsWindow(const PHLWINDOW& w) const;
        bool                              workspaceVisible() const;

        // The human's input always wins. Called before Hyprland processes the event.
        void handBackPointer();
        // newKey: the key that brought us here, Hyprland delivers it right after this
        void handBackKeyboard(std::optional<uint32_t> newKey = std::nullopt);
        // Hyprland already moved the human's focus.
        void onHumanPointerFocus();
        void onHumanKeyboardFocus();

        void onHumanActivity();
        void onCommit();
        void repairKeyboard();
        void repairPointer();
        void onPopupGrab(SP<CXDGPopupResource> popup);
        void onWindowClosed(PHLWINDOW w);
        void onWindowLeft(PHLWINDOW w); // to a workspace that is not ours
        // The agent copied something: its own clipboard, the human's stays as it is.
        void setSelection(SP<IDataSource> source);
        void animateFrame();
        CBox cursorDamageBox() const;

        // What this program starts from now on is not started by the agent.
        void              forgetProgram(pid_t pid);

        IPeer*            m_peer = nullptr;
        std::string       m_name;
        CHyprColor        m_color;

        PHLWORKSPACE      m_ws; // keeps the workspace alive while claimed
        std::string       m_lastGeometry;

        Vector2D          m_pos;    // global logical
        Vector2D          m_origin; // of the monitor that m_pos belongs to
        bool              m_hasPos = false;
        Clock::time_point m_clickAt, m_lastAction, m_lastCommit, m_humanUntil;
        bool              m_humanHere     = false;
        bool              m_kbChosen      = false; // m_kbWin was set since the claim
        bool              m_spawnLauncher = false; // the last program started may ask a running one for a window

        // cached cursor picture
        SP<Render::ITexture> m_cursorTex;
        float                m_cursorTexScale = 0;
        Vector2D             m_cursorTexSize; // logical
        int                  m_cursorTexKey = 0;

        struct SPointer {
            PHLWINDOWREF           win;
            WP<CWLSurfaceResource> surf;
            wl_client*             client   = nullptr;
            bool                   borrowed = false; // the human's pointer is inside the same client
            std::set<uint32_t>     buttons;
            Vector2D               origin;    // global position of the surface
            double                 scale = 1; // X11 windows count in physical pixels
            bool                   lost  = false;
            CHyprSignalListener    destroyed;
        } m_ptr;

        struct SKeyboard {
            WP<CWLSurfaceResource>  surf;
            wl_client*              client   = nullptr;
            bool                    borrowed = false;
            Clock::time_point       used; // last time this agent was about to type
            std::optional<uint32_t> held; // key that is down between two steps of a command
            CHyprSignalListener     destroyed;
        } m_kb;

        PHLWINDOWREF                       m_kbWin, m_activeWin;
        std::vector<WP<CXDGPopupResource>> m_popups;
        WP<CWLSurfaceResource>             m_closingPopup;
        Clock::time_point                  m_closingAt;
        Clock::time_point                  m_innerMenuAt; // when the last key or click went out that may close one
        WP<IDataSource>                    m_selection;
        SP<CClip>                          m_clip;  // m_selection, if it came with a `paste`
        WP<CWLDataOfferResource>           m_offer; // what m_kb.client got of it
        std::set<pid_t>                    m_pids;  // programs this agent started
        std::string                        m_spawnStem;
        Clock::time_point                  m_spawnAt;

      private:
        struct SJob {
            uint64_t    id = 0;
            std::string cmd;
            Args        args;
        };

        struct SSleep {
            CAgent* agent;
            int     ms;
            bool    await_ready() const noexcept {
                return ms < 0;
            }
            void await_suspend(std::coroutine_handle<> h) const {
                agent->m_waiting = h;
                agent->m_timer->updateTimeout(Ms(ms));
            }
            void await_resume() const noexcept {}
        };
        SSleep sleep(int ms) {
            return {this, ms};
        }

        struct STarget {
            PHLWINDOW              win;
            SP<CWLSurfaceResource> surf;
            Vector2D               origin;    // global position of the surface
            double                 scale = 1; // from logical pixels to those of the surface
        };

        enum eUser : uint8_t {
            USER_NOBODY,
            USER_AGENT,
            USER_HUMAN,
        };

        void                    pump();
        void                    run(const std::function<void()>& step);
        void                    finish();
        Task                    dispatch(const SJob& job);

        Vector2D                argPos(const Args& a) const;
        std::string             requireGeometry() const;
        Vector2D                toGlobal(const Vector2D& p) const;
        PHLWINDOW               argWindow(const Args& a) const;

        void                    requireReady() const;
        Task                    humanClear();
        eUser                   userOf(wl_client* client) const;
        Task                    clientFree(wl_client* client);

        STarget                 hit(const Vector2D& global) const;
        STarget                 target(const Vector2D& global) const; // same, but throws if there is nothing
        bool                    pointerSurfaceMapped() const;
        void                    pointTo(const STarget& t); // which is under m_pos
        void                    sendMotion();
        void                    releasePointer(bool humanEntered = false);
        void                    setPos(const Vector2D& p);
        Task                    glide(Vector2D to);
        Task                    hover(Vector2D to);
        Task                    aim(Vector2D to);
        void                    press(uint32_t button);
        void                    unpress(uint32_t button);

        void                    offerSelection();
        void                    setKbWindow(PHLWINDOW w);
        SP<CWLSurfaceResource>  kbSurface();
        Task                    ensureKeyboard();
        Task                    menuCloses(WP<CWLSurfaceResource> menu);
        WP<CWLSurfaceResource>  openMenu();
        WP<CWLSurfaceResource>  openPopup();
        void                    mayClosePopup();
        Task                    popupCloses();
        Task                    xFocusArrived(PHLWINDOW w);
        Task                    answered(PHLWINDOW w);
        void                    releaseKeyboard(std::optional<uint32_t> newKey = std::nullopt);
        void                    releaseKeys();
        void                    holdKeyboard(SP<CWLSurfaceResource> surf);
        void                    sendStroke(uint32_t code, uint32_t mods);
        void                    changeMods(uint32_t from, uint32_t to);
        void                    setActiveWindow(PHLWINDOW w);

        void                    doClaim(const Args& a);
        Task                    doClick(const Args& a);
        Task                    doButton(const Args& a, bool down);
        Task                    doDrag(const Args& a);
        Task                    doScroll(const Args& a);
        Task                    doType(const Args& a);
        Task                    doPaste(const Args& a);
        Task                    doKey(const Args& a);
        Task                    doFocus(const Args& a);
        Task                    doSettle(const Args& a);
        void                    doWindows();
        void                    doMark(const Args& a);
        void                    doSpawn(const Args& a);

        std::deque<SJob>        m_queue;
        Task                    m_task;
        SJob                    m_job;
        std::string             m_result;
        bool                    m_waitedForHuman = false;
        bool                    m_pumping        = false;
        bool                    m_running        = false; // a command is on the stack
        std::optional<uint32_t> m_ownButton;              // pressed by the running command
        std::optional<SError>   m_cancel;                 // cancelAll() came meanwhile
        uint32_t                m_mods = 0;
        std::coroutine_handle<> m_waiting;
        SP<CEventLoopTimer>     m_timer;
    };
}
