#pragma once

#include <hyprland/src/includes.hpp>
#include <chrono>
#include <coroutine>
#include <cstdint>
#include <cstring>
#include <deque>
#include <exception>
#include <functional>
#include <list>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#include <linux/input-event-codes.h>

#include <hyprland/src/plugins/PluginAPI.hpp>
#include <hyprland/src/Compositor.hpp>
#include <hyprland/src/config/ConfigValue.hpp>
#include <hyprland/src/debug/log/Logger.hpp>
#include <hyprland/src/config/values/types/IntValue.hpp>
#include <hyprland/src/config/values/types/StringValue.hpp>
#include <hyprland/src/desktop/state/FocusState.hpp>
#include <hyprland/src/desktop/state/ViewHitTester.hpp>
#include <hyprland/src/desktop/state/ViewState.hpp>
#include <hyprland/src/desktop/state/WindowState.hpp>
#include <hyprland/src/desktop/view/Popup.hpp>
#include <hyprland/src/desktop/view/window/Window.hpp>
#include <hyprland/src/desktop/view/window/WindowPresentation.hpp>
#include <hyprland/src/event/EventBus.hpp>
#include <hyprland/src/helpers/time/Time.hpp>
#include <hyprland/src/managers/SeatManager.hpp>
#include <hyprland/src/managers/SessionLockManager.hpp>
#include <hyprland/src/managers/eventLoop/EventLoopManager.hpp>
#include <hyprland/src/managers/eventLoop/EventLoopTimer.hpp>
#include <hyprland/src/managers/input/InputManager.hpp>
#include <hyprland/src/output/Monitor.hpp>
#include <hyprland/src/protocols/PrimarySelection.hpp>
#include <hyprland/src/protocols/XDGShell.hpp>
#include <hyprland/src/protocols/core/Compositor.hpp>
#include <hyprland/src/protocols/core/DataDevice.hpp>
#include <hyprland/src/protocols/core/Seat.hpp>
#include <hyprland/src/protocols/core/Subcompositor.hpp>
#include <hyprland/src/render/Renderer.hpp>
#include <hyprland/src/workspace/HLWorkspace.hpp>

namespace Hyprmate {
    inline HANDLE handle = nullptr;

    using Clock = std::chrono::steady_clock;
    using Ms    = std::chrono::milliseconds;

    inline uint32_t nowMs() {
        return std::chrono::duration_cast<Ms>(Clock::now().time_since_epoch()).count();
    }

    inline int64_t since(Clock::time_point tp) {
        return std::chrono::duration_cast<Ms>(Clock::now() - tp).count();
    }

    // A command failed; reported to the client as `err code=... msg=...`.
    // code is one of the error codes of docs/protocol.md.
    struct SError : std::exception {
        SError(std::string code_, std::string msg_) : code(std::move(code_)), msg(std::move(msg_)) {}
        const char* what() const noexcept override {
            return msg.c_str();
        }
        std::string code, msg;
    };

    // An exception that reaches C code or Hyprland's event loop ends the session. Timers, sockets
    // and scripts of the user therefore call the plugin through this.
    template <typename F>
    void guarded(F&& f) noexcept {
        try {
            f();
        } catch (const std::exception& e) { LOG(Log::ERR, "[hyprmate] {}", e.what()); } catch (...) {
            LOG(Log::ERR, "[hyprmate] unknown exception");
        }
    }

    struct SConfig {
        SP<Config::Values::CIntValue>    glideMs, graceMs, showCursor, showLabel, cursorSize;
        SP<Config::Values::CStringValue> stopKey;
    };
    inline SConfig config;
}
