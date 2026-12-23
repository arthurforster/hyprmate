#include "seat.hpp"
#include "keymap.hpp"

using namespace Offhand;

constexpr double            NOTCH = 15.0; // what libinput reports for one wheel click

static std::deque<uint32_t> agentSerials;

static uint32_t             timeStamp() {
    return Seat::timeOverride ? Seat::timeOverride : nowMs();
}

static uint32_t agentSerial(SP<CWLSeatResource> seat, bool enter = false) {
    const auto S = g_pSeatManager->nextSerial(seat, enter);
    agentSerials.push_back(S);
    if (agentSerials.size() > 512)
        agentSerials.pop_front();
    return S;
}

bool Seat::isAgentSerial(uint32_t serial) {
    return std::ranges::find(agentSerials, serial) != agentSerials.end();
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
        const auto SEAT = p->m_owner.lock();
        p->m_resource->sendEnter(human ? g_pSeatManager->nextSerial(SEAT, true) : agentSerial(SEAT, true), surf->getResource().get(), wl_fixed_from_double(local.x),
                                 wl_fixed_from_double(local.y));
    });
}

void Seat::ptrLeave(SP<CWLSurfaceResource> surf) {
    if (!alive(surf))
        return;
    pointers(surf->client(), [&](const auto& p) { p->m_resource->sendLeave(g_pSeatManager->nextSerial(p->m_owner.lock()), surf->getResource().get()); });
}

void Seat::ptrMotion(wl_client* client, const Vector2D& local) {
    pointers(client, [&](const auto& p) { p->m_resource->sendMotion(timeStamp(), wl_fixed_from_double(local.x), wl_fixed_from_double(local.y)); });
}

void Seat::ptrButton(wl_client* client, uint32_t button, bool pressed) {
    pointers(client, [&](const auto& p) {
        p->m_resource->sendButton(agentSerial(p->m_owner.lock()), timeStamp(), button, pressed ? WL_POINTER_BUTTON_STATE_PRESSED : WL_POINTER_BUTTON_STATE_RELEASED);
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

void Seat::kbEnter(SP<CWLSurfaceResource> surf, const std::vector<uint32_t>& keys) {
    if (!alive(surf))
        return;
    wl_array arr;
    wl_array_init(&arr);
    if (!keys.empty()) {
        if (void* p = wl_array_add(&arr, keys.size() * sizeof(uint32_t)))
            memcpy(p, keys.data(), keys.size() * sizeof(uint32_t));
    }
    keyboards(surf->client(), [&](const auto& k) { k->m_resource->sendEnter(g_pSeatManager->nextSerial(k->m_owner.lock()), surf->getResource().get(), &arr); });
    wl_array_release(&arr);
}

void Seat::kbLeave(SP<CWLSurfaceResource> surf) {
    if (!alive(surf))
        return;
    keyboards(surf->client(), [&](const auto& k) { k->m_resource->sendLeave(g_pSeatManager->nextSerial(k->m_owner.lock()), surf->getResource().get()); });
}

void Seat::kbKey(wl_client* client, uint32_t code, bool pressed) {
    keyboards(client, [&](const auto& k) {
        k->m_resource->sendKey(agentSerial(k->m_owner.lock()), timeStamp(), code, pressed ? WL_KEYBOARD_KEY_STATE_PRESSED : WL_KEYBOARD_KEY_STATE_RELEASED);
    });
}

void Seat::kbMods(wl_client* client, uint32_t depressed) {
    keyboards(client, [&](const auto& k) { k->m_resource->sendModifiers(g_pSeatManager->nextSerial(k->m_owner.lock()), depressed, 0, 0, 0); });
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

bool Seat::humanPointerIn(wl_client* client) {
    const auto& FOCUS = g_pSeatManager->m_state.pointerFocus;
    return client && FOCUS && FOCUS->client() == client;
}

bool Seat::humanKeyboardIn(wl_client* client) {
    const auto& FOCUS = g_pSeatManager->m_state.keyboardFocus;
    return client && FOCUS && FOCUS->client() == client;
}
