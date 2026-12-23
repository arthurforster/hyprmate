#include "keymap.hpp"
#include "manager.hpp"

#include <hyprland/src/ipc/s1/S1.hpp>
#include <hyprland/src/render/OpenGL.hpp>

using namespace HP;

static SP<IPC::Socket1::SCommand> ctlCommand;

static void toggle() {
    manager->m_stopped ? manager->resume() : manager->stop();
}

static std::string control(const std::string& what) {
    if (what == "stop")
        manager->stop();
    else if (what == "resume")
        manager->resume();
    else if (what == "toggle")
        toggle();
    else if (what != "status" && !what.empty())
        return "usage: hyprctl hyprpointer [status|stop|resume|toggle]\n";
    return manager->status();
}

template <void (*FN)()>
static int luaCall(lua_State*) {
    if (manager)
        FN();
    return 0;
}

APICALL EXPORT std::string PLUGIN_API_VERSION() {
    return HYPRLAND_API_VERSION;
}

APICALL EXPORT PLUGIN_DESCRIPTION_INFO PLUGIN_INIT(HANDLE h) {
    handle = h;

    const std::string RUNNING = __hyprland_api_get_hash(), BUILT = __hyprland_api_get_client_hash();
    if (RUNNING != BUILT) {
        HyprlandAPI::addNotification(handle, "hyprpointer was built for another Hyprland version. Please rebuild it.", CHyprColor(0xffff5555), 10000);
        throw std::runtime_error("[hyprpointer] version mismatch");
    }

    using Config::Values::CIntValue;
    config.glideMs    = makeShared<CIntValue>("plugin:hyprpointer:glide_ms", "how long a visible agent pointer glides over 600 px; 0 = jump", 140, Config::Values::SIntValueOptions{.min = 0, .max = 2000});
    config.graceMs    = makeShared<CIntValue>("plugin:hyprpointer:grace_ms", "how long an agent waits after you used its workspace", 1200, Config::Values::SIntValueOptions{.min = 0, .max = 10000});
    config.showCursor = makeShared<CIntValue>("plugin:hyprpointer:show_cursor", "draw the agents' pointers", 1, Config::Values::SIntValueOptions{.min = 0, .max = 1});
    config.showLabel  = makeShared<CIntValue>("plugin:hyprpointer:show_label", "write the agent's name next to its pointer", 1, Config::Values::SIntValueOptions{.min = 0, .max = 1});
    config.cursorSize = makeShared<CIntValue>("plugin:hyprpointer:cursor_size", "size of the agents' pointers", 26, Config::Values::SIntValueOptions{.min = 12, .max = 96});
    for (const auto& V : {config.glideMs, config.graceMs, config.showCursor, config.showLabel, config.cursorSize})
        HyprlandAPI::addConfigValueV2(handle, V);

    keymap  = std::make_unique<CAgentKeymap>();
    manager = std::make_unique<CManager>();

    ctlCommand = HyprlandAPI::registerHyprCtlCommand(handle, {.name = "hyprpointer", .match = IPC::Socket1::COMMAND_MATCH_PREFIX, .handler = [](const IPC::Socket1::SRequest& r) {
                                                                  const auto SPACE = r.command.find(' ');
                                                                  return IPC::Socket1::SResponse{control(SPACE == std::string::npos ? "" : r.command.substr(SPACE + 1))};
                                                              }});
    HyprlandAPI::addLuaFunction(handle, "hyprpointer", "stop", luaCall<+[] { manager->stop(); }>);
    HyprlandAPI::addLuaFunction(handle, "hyprpointer", "resume", luaCall<+[] { manager->resume(); }>);
    HyprlandAPI::addLuaFunction(handle, "hyprpointer", "toggle", luaCall<+[] { toggle(); }>);

    return {"hyprpointer", "Own mouse and keyboard for AI agents, next to yours", "Arthur Forster", HYPRPOINTER_VERSION};
}

APICALL EXPORT void PLUGIN_EXIT() {
    if (ctlCommand)
        HyprlandAPI::unregisterHyprCtlCommand(handle, ctlCommand);
    ctlCommand.reset();
    if (Render::GL::g_pHyprOpenGL)
        Render::GL::g_pHyprOpenGL->makeEGLCurrent();
    manager.reset();
    clearTextures();
    keymap.reset();
    config = {};
}
