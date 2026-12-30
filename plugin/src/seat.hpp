#pragma once

#include "common.hpp"

// Sends wl_pointer / wl_keyboard events straight to one client, next to Hyprland's own seat
// state. Hyprland keeps believing that only the human's device has focus; everything the
// human's focus needs to survive that is in CAgent (borrowing) and CManager (handing back).
namespace Hyprmate::Seat {
    // Time stamp of the next events; 0 = now. Keeps a double click a double click even when the
    // machine is too busy to send it at the right pace.
    inline uint32_t timeOverride = 0;

    void            ptrEnter(SP<CWLSurfaceResource> surf, const Vector2D& local, bool human = false);
    void            ptrLeave(SP<CWLSurfaceResource> surf);
    void            ptrMotion(wl_client* client, const Vector2D& local);
    void            ptrButton(wl_client* client, uint32_t button, bool pressed);
    void            ptrAxis(wl_client* client, wl_pointer_axis axis, double notches);
    void            ptrFrame(wl_client* client);

    void            kbEnter(SP<CWLSurfaceResource> surf, const std::vector<uint32_t>& keys = {}, bool human = false);
    void            kbLeave(SP<CWLSurfaceResource> surf);
    void            kbKey(wl_client* client, uint32_t code, bool pressed);
    void            kbMods(wl_client* client, uint32_t depressed);
    void            kbAgentKeymap(wl_client* client);
    // keymap and modifiers of the human's keyboard
    void kbHumanKeymap(wl_client* client);
    void kbHumanMods(wl_client* client);
    // False when the agent's keymap is new, or Hyprland sent the client another one in the meantime.
    // Works because kbAgentKeymap leaves a tag where Hyprland remembers the client's keymap.
    bool kbHasAgentKeymap(wl_client* client);

    // Tells the client what is in the clipboard. Hyprland does this only for the human's focus.
    WP<CWLDataOfferResource> offerSelection(wl_client* client, SP<IDataSource> source);

    // Is the human's pointer / keyboard focus inside this client?
    bool humanPointerIn(wl_client* client);
    bool humanKeyboardIn(wl_client* client);

    // Was this serial sent with an agent's input?
    bool isAgentSerial(uint32_t serial);
}
