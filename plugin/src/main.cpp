#include "keymap.hpp"
#include "manager.hpp"

#include <hyprland/src/ipc/s1/S1.hpp>
#include <hyprland/src/render/OpenGL.hpp>

using namespace Hyprmate;

static SP<IPC::Socket1::SCommand> ctlCommand;

static std::string                control(const std::string& what) {
    if (what == "stop")
        manager->stop();
    else if (what == "resume")
        manager->resume();
    else if (what == "toggle")
        manager->toggle();
    else if (what != "status" && !what.empty())
        return "usage: hyprctl hyprmate [status|stop|resume|toggle]\n";
    return manager->status();
}

template <void (*FN)()>
static int luaCall(lua_State*) {
    if (manager)
        guarded(FN);
    return 0;
}

static void start() {
    keymap  = std::make_unique<CAgentKeymap>();
    manager = std::make_unique<CManager>();

    using Config::Values::CIntValue;
    config.glideMs = makeShared<CIntValue>("plugin:hyprmate:glide_ms", "how long a visible agent pointer glides over 600 px; 0 = jump", 140,
                                           Config::Values::SIntValueOptions{.min = 0, .max = 2000});
    config.graceMs =
        makeShared<CIntValue>("plugin:hyprmate:grace_ms", "how long an agent waits after you used its workspace", 1200, Config::Values::SIntValueOptions{.min = 0, .max = 10000});
    config.showCursor = makeShared<CIntValue>("plugin:hyprmate:show_cursor", "draw the agents' pointers", 1, Config::Values::SIntValueOptions{.min = 0, .max = 1});
    config.showLabel  = makeShared<CIntValue>("plugin:hyprmate:show_label", "write the agent's name next to its pointer", 1, Config::Values::SIntValueOptions{.min = 0, .max = 1});
    config.cursorSize = makeShared<CIntValue>("plugin:hyprmate:cursor_size", "size of the agents' pointers", 26, Config::Values::SIntValueOptions{.min = 12, .max = 96});
    for (const auto& V : {config.glideMs, config.graceMs, config.showCursor, config.showLabel, config.cursorSize})
        HyprlandAPI::addConfigValueV2(handle, V);
    config.stopKey = makeShared<Config::Values::CStringValue>("plugin:hyprmate:stop_key", "stops all agents, or lets them continue; empty = no key", "SUPER + SHIFT + Escape");
    HyprlandAPI::addConfigValueV2(handle, config.stopKey);

    ctlCommand = HyprlandAPI::registerHyprCtlCommand(handle, {.name = "hyprmate", .match = IPC::Socket1::COMMAND_MATCH_PREFIX, .handler = [](const IPC::Socket1::SRequest& r) {
                                                                  const auto SPACE = r.command.find(' ');
                                                                  return IPC::Socket1::SResponse{control(SPACE == std::string::npos ? "" : r.command.substr(SPACE + 1))};
                                                              }});
    HyprlandAPI::addLuaFunction(handle, "hyprmate", "stop", luaCall<+[] { manager->stop(); }>);
    HyprlandAPI::addLuaFunction(handle, "hyprmate", "resume", luaCall<+[] { manager->resume(); }>);
    HyprlandAPI::addLuaFunction(handle, "hyprmate", "toggle", luaCall<+[] { manager->toggle(); }>);
}

APICALL EXPORT std::string PLUGIN_API_VERSION() {
    return HYPRLAND_API_VERSION;
}

APICALL EXPORT void PLUGIN_EXIT() {
    if (ctlCommand)
        HyprlandAPI::unregisterHyprCtlCommand(handle, ctlCommand);
    ctlCommand.reset();
    if (Render::GL::g_pHyprOpenGL)
        Render::GL::g_pHyprOpenGL->makeEGLCurrent();
    if (manager)
        manager->disconnectAll();
    manager.reset();
    clearTextures();
    keymap.reset();
    config = {};
}

APICALL EXPORT PLUGIN_DESCRIPTION_INFO PLUGIN_INIT(HANDLE h) {
    handle = h;

    const std::string RUNNING = __hyprland_api_get_hash(), BUILT = __hyprland_api_get_client_hash();
    if (RUNNING != BUILT) {
        HyprlandAPI::addNotification(handle, "hyprmate was built for another Hyprland version. Please rebuild it.", CHyprColor(0xffff5555), 10000);
        throw std::runtime_error("[hyprmate] version mismatch");
    }

    try {
        start();
    } catch (...) {
        PLUGIN_EXIT(); // Hyprland does not call it when loading failed
        throw;
    }
    return {"hyprmate", "Own mouse and keyboard for AI agents, next to yours", "Arthur Forster", HYPRMATE_VERSION};
}
