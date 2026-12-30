#include "seat.hpp"
#include "keymap.hpp"

using namespace Hyprmate;

constexpr double NOTCH = 15.0; // what libinput reports for one wheel click

static uint32_t  timeStamp() {
    return Seat::timeOverride ? Seat::timeOverride : nowMs();
}

// The last serials sent for agents, in the order they were made.
class CSerials {
  public:
    explicit CSerials(size_t max) : m_max(max) {}

    // Hyprland does not learn about it: a serial it knows would allow the application to take the
    // human's focus with xdg-activation, and would push out one of the human's.
    uint32_t next() {
        m_list.push_back(wl_display_next_serial(g_pCompositor->m_wlDisplay));
        if (m_list.size() > m_max)
            m_list.pop_front();
        return m_list.back();
    }
    bool contains(uint32_t serial) const {
        return std::ranges::binary_search(m_list, serial, [](uint32_t a, uint32_t b) { return static_cast<int32_t>(a - b) < 0; });
    }

  private:
    size_t               m_max;
    std::deque<uint32_t> m_list;
};

// Apart, so that a long text does not push out the click that opens a menu.
static CSerials buttonSerials(1024), otherSerials(65536);

bool            Seat::isAgentSerial(uint32_t serial) {
    return buttonSerials.contains(serial) || otherSerials.contains(serial);
}

template <typename F>
static void pointers(wl_client* client, F&& fn) {
    for (const auto& P : PROTO::seat->m_pointers) {
        if (P && P->good() && P->m_owner && P->m_owner->client() == client)
            fn(P);
    }
}

template <typename F>
static void keyboards(wl_client* client, F&& fn) {
    for (const auto& K : PROTO::seat->m_keyboards) {
        if (K && K->good() && K->m_owner && K->m_owner->client() == client)
            fn(K);
    }
}

static bool alive(const SP<CWLSurfaceResource>& s) {
    return s && s->getResource() && s->getResource()->resource();
}

void Seat::ptrEnter(SP<CWLSurfaceResource> surf, const Vector2D& local, bool human) {
    if (!alive(surf))
        return;
    pointers(surf->client(), [&](const auto& p) {
        p->m_resource->sendEnter(human ? g_pSeatManager->nextSerial(p->m_owner.lock(), true) : otherSerials.next(), surf->getResource().get(), wl_fixed_from_double(local.x),
                                 wl_fixed_from_double(local.y));
    });
}

void Seat::ptrLeave(SP<CWLSurfaceResource> surf) {
    if (!alive(surf))
        return;
    pointers(surf->client(), [&](const auto& p) { p->m_resource->sendLeave(otherSerials.next(), surf->getResource().get()); });
}

void Seat::ptrMotion(wl_client* client, const Vector2D& local) {
    pointers(client, [&](const auto& p) { p->m_resource->sendMotion(timeStamp(), wl_fixed_from_double(local.x), wl_fixed_from_double(local.y)); });
}

void Seat::ptrButton(wl_client* client, uint32_t button, bool pressed) {
    pointers(client, [&](const auto& p) {
        p->m_resource->sendButton(buttonSerials.next(), timeStamp(), button, pressed ? WL_POINTER_BUTTON_STATE_PRESSED : WL_POINTER_BUTTON_STATE_RELEASED);
    });
}

void Seat::ptrAxis(wl_client* client, wl_pointer_axis axis, double notches) {
    pointers(client, [&](const auto& p) {
        const int V = p->version();
        if (V >= 5)
            p->m_resource->sendAxisSource(WL_POINTER_AXIS_SOURCE_WHEEL);
        if (V >= 9)
            p->m_resource->sendAxisRelativeDirection(axis, WL_POINTER_AXIS_RELATIVE_DIRECTION_IDENTICAL);
        if (V >= 8)
            p->m_resource->sendAxisValue120(axis, static_cast<int32_t>(std::lround(notches * 120)));
        else if (V >= 5 && std::abs(notches) >= 1)
            p->m_resource->sendAxisDiscrete(axis, static_cast<int32_t>(std::lround(notches)));
        p->m_resource->sendAxis(timeStamp(), axis, wl_fixed_from_double(notches * NOTCH));
    });
}

void Seat::ptrFrame(wl_client* client) {
    pointers(client, [&](const auto& p) {
        if (p->version() >= 5)
            p->m_resource->sendFrame();
    });
}

void Seat::kbEnter(SP<CWLSurfaceResource> surf, const std::vector<uint32_t>& keys, bool human) {
    if (!alive(surf))
        return;
    wl_array arr;
    wl_array_init(&arr);
    if (!keys.empty()) {
        if (void* p = wl_array_add(&arr, keys.size() * sizeof(uint32_t)))
            memcpy(p, keys.data(), keys.size() * sizeof(uint32_t));
    }
    keyboards(surf->client(),
              [&](const auto& k) { k->m_resource->sendEnter(human ? g_pSeatManager->nextSerial(k->m_owner.lock()) : otherSerials.next(), surf->getResource().get(), &arr); });
    wl_array_release(&arr);
}

void Seat::kbLeave(SP<CWLSurfaceResource> surf) {
    if (!alive(surf))
        return;
    keyboards(surf->client(), [&](const auto& k) { k->m_resource->sendLeave(otherSerials.next(), surf->getResource().get()); });
}

void Seat::kbKey(wl_client* client, uint32_t code, bool pressed) {
    keyboards(client,
              [&](const auto& k) { k->m_resource->sendKey(otherSerials.next(), timeStamp(), code, pressed ? WL_KEYBOARD_KEY_STATE_PRESSED : WL_KEYBOARD_KEY_STATE_RELEASED); });
}

void Seat::kbMods(wl_client* client, uint32_t depressed) {
    keyboards(client, [&](const auto& k) { k->m_resource->sendModifiers(otherSerials.next(), depressed, 0, 0, 0); });
}

void Seat::kbAgentKeymap(wl_client* client) {
    keyboards(client, [&](const auto& k) {
        k->m_resource->sendKeymap(WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1, keymap->fd(), keymap->size());
        k->m_lastKeymap = keymap->tag();
    });
}

void Seat::kbHumanKeymap(wl_client* client) {
    const auto KB = g_pSeatManager->m_keyboard.lock();
    keyboards(client, [&](const auto& k) {
        k->m_lastKeymap = ""; // Hyprland skips a keymap it believes the client has
        if (KB)
            k->sendKeymap(KB);
    });
}

void Seat::kbHumanMods(wl_client* client) {
    const auto KB = g_pSeatManager->m_keyboard.lock();
    if (!KB)
        return;
    const auto& M = KB->m_modifiersState;
    keyboards(client, [&](const auto& k) { k->m_resource->sendModifiers(g_pSeatManager->nextSerial(k->m_owner.lock()), M.depressed, M.latched, M.locked, M.group); });
}

bool Seat::kbHasAgentKeymap(wl_client* client) {
    bool all = true;
    keyboards(client, [&](const auto& k) { all = all && k->m_lastKeymap == keymap->tag(); });
    return all;
}

WP<CWLDataOfferResource> Seat::offerSelection(wl_client* client, SP<IDataSource> source) {
    const auto DEVICE = PROTO::data->dataDeviceForClient(client);
    if (!DEVICE || DEVICE->type() != DATA_SOURCE_TYPE_WAYLAND)
        return {};
    const auto BEFORE = PROTO::data->m_offers.size();
    PROTO::data->sendSelectionToDevice(DEVICE, source);
    return PROTO::data->m_offers.size() > BEFORE ? PROTO::data->m_offers.back() : WP<CWLDataOfferResource>{};
}

bool Seat::humanPointerIn(wl_client* client) {
    const auto& FOCUS = g_pSeatManager->m_state.pointerFocus;
    return client && FOCUS && FOCUS->client() == client;
}

bool Seat::humanKeyboardIn(wl_client* client) {
    const auto& FOCUS = g_pSeatManager->m_state.keyboardFocus;
    return client && FOCUS && FOCUS->client() == client;
}
