#pragma once

#include "common.hpp"

#include <functional>

#include <hyprland/src/keybinds/Manager.hpp>

namespace Hyprmate {
    // The key that stops all agents, there without a line in the user's configuration.
    class CStopKey {
      public:
        explicit CStopKey(std::function<void()> pressed) : m_pressed(std::move(pressed)) {}
        ~CStopKey();

        // Hyprland forgets all binds when it reads its configuration, so call this after every time.
        void        apply();

        const char* state() const; // "active", "off", "taken" by the user's configuration or "invalid"
        std::string key() const;

      private:
        void                  remove();
        const char*           bind(); // returns the new state
        std::string           problem() const;

        std::function<void()> m_pressed;
        Keybinds::PBind       m_bind;
        const char*           m_state = "off";
        std::string           m_error, m_reported;
    };
}
