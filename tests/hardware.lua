-- A Hyprland session that runs tests/hardware.sh and then ends. See docs/hardware.md.
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })
hl.config({
    input = { kb_layout = "us" },
    debug = { disable_logs = false }, -- for the tests that fail
    misc = { disable_hyprland_logo = true, disable_splash_rendering = true },
})
hl.on("hyprland.start", function() hl.exec_cmd("/var/tmp/hyprmate-test/hardware.sh inside") end)
-- A way out if something hangs.
hl.bind("CTRL + ALT + Q", hl.dsp.exit(), { locked = true })
