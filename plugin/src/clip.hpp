#pragma once

#include "args.hpp"

#include <hyprutils/os/FileDescriptor.hpp>

namespace Hyprmate {
    // What an agent pastes without having copied it in a program: a text, a file, a picture. Lives in
    // the agent's clipboard like anything else; the human's is not involved.
    class CClip : public IDataSource {
      public:
        explicit CClip(const Args& a); // throws SError
        ~CClip() override;
        CClip(const CClip&) = delete;

        bool                     taken() const;     // somebody asked for it
        bool                     delivered() const; // taken, and everything asked for is written

        std::vector<std::string> mimes() override;
        void                     send(const std::string& mime, Hyprutils::OS::CFileDescriptor fd) override;
        void                     accepted(const std::string& mime) override {}
        void                     cancelled() override {}
        void                     error(uint32_t code, const std::string& msg) override {}

      private:
        // The same content under all its names.
        struct SContent {
            std::vector<std::string>       mimes;
            Hyprutils::OS::CFileDescriptor file;
            off_t                          size = 0;
        };

        struct STransfer {
            CClip*                         clip    = nullptr;
            const SContent*                content = nullptr;
            Hyprutils::OS::CFileDescriptor out;
            off_t                          done   = 0;
            wl_event_source*               source = nullptr;
            bool                           step(); // false: finished or failed
            ~STransfer();
        };

        void                                  addText(std::vector<std::string> mimes, const std::string& text);
        void                                  addFile(const std::string& mime, const std::string& path);

        std::vector<SContent>                 m_contents; // does not change after the constructor
        std::list<std::unique_ptr<STransfer>> m_transfers;
        bool                                  m_taken = false;
    };
}
