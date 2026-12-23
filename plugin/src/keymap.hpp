#pragma once

#include "common.hpp"
#include <xkbcommon/xkbcommon.h>

namespace HP {
    // The keymap agents type with: a US layout (independent of the user's one) whose unused
    // keycodes are filled on demand with characters the layout does not have.
    class CAgentKeymap {
      public:
        CAgentKeymap();
        ~CAgentKeymap();

        struct SStroke {
            uint32_t code = 0; // evdev code
            uint32_t mods = 0; // xkb modifier mask
        };

        struct SModifier {
            uint32_t mask, code;
        };
        static const std::vector<SModifier>& modifiers();

        // Makes sure every character of the text has a key. May bump generation().
        void                   prepare(const std::u32string& text);
        std::optional<SStroke> strokeFor(char32_t c) const;
        // "ctrl+shift+t"; throws SError
        SStroke                parseCombo(const std::string& combo) const;
        static uint32_t        parseMods(const std::string& mods);

        uint64_t               generation() const {
            return m_generation;
        }
        int fd() const {
            return m_fd;
        }
        uint32_t size() const {
            return m_size;
        }

      private:
        void                                  publish();

        std::string                           m_base;
        std::unordered_map<char32_t, SStroke> m_chars;
        std::unordered_map<uint32_t, SStroke> m_syms;
        std::vector<std::pair<uint32_t, std::string>> m_free; // evdev code, xkb name
        std::vector<char32_t>                 m_extra;        // parallel to m_free
        size_t                                m_next       = 0;
        uint64_t                              m_generation = 0;
        int                                   m_fd         = -1;
        uint32_t                              m_size       = 0;
    };

    inline std::unique_ptr<CAgentKeymap> keymap;

    std::u32string                       utf8to32(const std::string& s);
}
