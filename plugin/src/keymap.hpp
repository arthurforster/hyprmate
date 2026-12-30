#pragma once

#include "common.hpp"
#include <xkbcommon/xkbcommon.h>

namespace Hyprmate {
    // The keymap agents type with: a US layout (independent of the user's one) where rarely used
    // keys are filled on demand with characters the layout does not have.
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

        // Gives as many characters from the start of the text a key as fit (at least the first).
        // May publish a new keymap and take keys away from characters prepared earlier.
        void                   prepare(std::u32string_view text);
        std::optional<SStroke> strokeFor(char32_t c) const;
        // "ctrl+shift+t"; throws SError
        SStroke         parseCombo(const std::string& combo) const;
        static uint32_t parseMods(const std::string& mods);

        // Different for every published keymap.
        const std::string& tag() const {
            return m_tag;
        }
        int fd() const {
            return m_fd;
        }
        uint32_t size() const {
            return m_size;
        }

      private:
        void publish();

        // the US layout, never changes after construction
        struct {
            std::string                           text;
            std::unordered_map<char32_t, SStroke> chars;
            std::unordered_map<uint32_t, SStroke> syms;
        } m_base;

        struct SSpareKey {
            uint32_t    code = 0; // evdev code
            std::string name;     // xkb name
            char32_t    character = 0;
        };
        std::vector<SSpareKey>                m_spare;
        std::unordered_map<char32_t, SStroke> m_extra; // characters on spare keys
        size_t                                m_next      = 0;
        uint64_t                              m_published = 0;
        std::string                           m_tag;
        int                                   m_fd   = -1;
        uint32_t                              m_size = 0;
    };

    inline std::unique_ptr<CAgentKeymap> keymap;

    std::u32string                       utf8to32(const std::string& s);
}
