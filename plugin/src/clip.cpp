#include "clip.hpp"

#include <fcntl.h>
#include <sys/mman.h>
#include <sys/sendfile.h>
#include <sys/stat.h>
#include <unistd.h>

using namespace Hyprmate;
using Hyprutils::OS::CFileDescriptor;

constexpr off_t  MAX_SIZE      = 64 * 1024 * 1024;
constexpr size_t MAX_TRANSFERS = 16; // at once; a program that asks and never reads must not use up our files

static bool      validMime(const std::string& s) {
    const auto OK = [](unsigned char c) { return std::isalnum(c) || (c && std::strchr("/+-._;=", c)); };
    return s.size() < 100 && std::ranges::count(s, '/') == 1 && std::ranges::all_of(s, OK);
}

CClip::CClip(const Args& a) {
    if (a.contains("text"))
        addText({"text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING", "TEXT"}, argStr(a, "text"));
    if (a.contains("data")) {
        const auto MIME = argStr(a, "mime");
        if (!validMime(MIME))
            throw SError{"proto", "mime must look like image/png"};
        addFile(MIME, argStr(a, "data"));
    }
    if (a.contains("file")) {
        const auto PATH = argStr(a, "file");
        if (!PATH.starts_with('/') || PATH.contains('\0'))
            throw SError{"proto", "file must be an absolute path"};
        const auto URI = "file://" + encode(PATH);
        addText({"text/uri-list"}, URI + "\r\n");
        addText({"x-special/gnome-copied-files"}, "copy\n" + URI);
    }
    if (m_contents.empty())
        throw SError{"proto", "missing argument: text, file or data"};
}

CClip::~CClip() {
    m_events.destroy.emit();
}

void CClip::addText(std::vector<std::string> mimes, const std::string& text) {
    SContent c{.mimes = std::move(mimes), .file = CFileDescriptor{memfd_create("hyprmate-clip", MFD_CLOEXEC)}, .size = static_cast<off_t>(text.size())};
    for (size_t done = 0; done < text.size();) {
        const auto N = write(c.file.get(), text.data() + done, text.size() - done);
        if (N < 0 && errno == EINTR)
            continue;
        if (N <= 0)
            throw SError{"failed", "no memory for the clipboard"};
        done += N;
    }
    m_contents.emplace_back(std::move(c));
}

void CClip::addFile(const std::string& mime, const std::string& path) {
    CFileDescriptor file{open(path.c_str(), O_RDONLY | O_CLOEXEC | O_NONBLOCK | O_NOCTTY)};
    struct stat     st = {};
    if (!file.isValid() || fstat(file.get(), &st) != 0)
        throw SError{"failed", "cannot read data: " + std::string(strerror(errno))};
    if (!S_ISREG(st.st_mode) || st.st_size > MAX_SIZE)
        throw SError{"proto", "data must be a file of at most 64 MiB"};
    m_contents.emplace_back(SContent{.mimes = {mime}, .file = std::move(file), .size = st.st_size});
}

bool CClip::taken() const {
    return m_taken;
}

bool CClip::delivered() const {
    return m_taken && m_transfers.empty();
}

std::vector<std::string> CClip::mimes() {
    std::vector<std::string> all;
    for (const auto& C : m_contents)
        all.insert(all.end(), C.mimes.begin(), C.mimes.end());
    return all;
}

CClip::STransfer::~STransfer() {
    if (source)
        wl_event_source_remove(source);
}

bool CClip::STransfer::step() {
    const auto N = sendfile(out.get(), content->file.get(), &done, content->size - done);
    if (N < 0 && (errno == EINTR || (errno == EAGAIN && source)))
        return true;
    return N > 0 && done < content->size;
}

void CClip::send(const std::string& mime, CFileDescriptor fd) {
    const auto IT = std::ranges::find_if(m_contents, [&](const auto& c) { return std::ranges::contains(c.mimes, mime); });
    if (IT == m_contents.end() || !fd.isValid())
        return; // closing it tells the program that there is nothing
    m_taken = true;
    if (m_transfers.size() >= MAX_TRANSFERS)
        m_transfers.pop_front();

    auto transfer     = std::make_unique<STransfer>();
    transfer->clip    = this;
    transfer->content = &*IT;
    transfer->out     = std::move(fd);
    // Nobody may keep the session waiting by not reading.
    fcntl(transfer->out.get(), F_SETFL, fcntl(transfer->out.get(), F_GETFL) | O_NONBLOCK);
    transfer->source = wl_event_loop_add_fd(
        g_pCompositor->m_wlEventLoop, transfer->out.get(), WL_EVENT_WRITABLE,
        [](int, uint32_t, void* data) {
            auto* self = static_cast<STransfer*>(data);
            if (!self->step())
                std::erase_if(self->clip->m_transfers, [self](const auto& t) { return t.get() == self; });
            return 0;
        },
        transfer.get());
    if (transfer->source)
        m_transfers.emplace_back(std::move(transfer));
    else
        while (transfer->step()) {} // not a pipe but a file, which takes everything at once
}
