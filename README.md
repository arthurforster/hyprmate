<div align="center">

<img src="docs/assets/logo.svg" width="112" alt="">

# Hyprmate

**AI agents with their own mouse and keyboard in your [Hyprland](https://hypr.land) session.<br>Yours stay free.**

[![CI](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml)
[![Hyprland 0.57.2](https://img.shields.io/badge/Hyprland-0.57.2-89b4fa)](#requirements)
[![MCP](https://img.shields.io/badge/MCP-server-ff7a45)](https://modelcontextprotocol.io)
[![MIT](https://img.shields.io/badge/license-MIT-3ecf8e)](LICENSE)

**English** · [Deutsch](docs/i18n/README.de.md) · [Español](docs/i18n/README.es.md) ·
[Français](docs/i18n/README.fr.md) · [Português](docs/i18n/README.pt-BR.md) ·
[Русский](docs/i18n/README.ru.md) · [简体中文](docs/i18n/README.zh-CN.md) ·
[日本語](docs/i18n/README.ja.md)

<img src="docs/assets/demo.webp" width="860" alt="You write code while an agent fills in a form on another workspace, shown live in a small window">

You write code while an agent plans a trip on workspace 2, shown live with `hyprmate view`.<br>Filmed picture by picture in a virtual machine, so the speed is not the real one.

[Install](#install) · [First use](#first-use) · [Commands](#commands) · [Options](#options) · [How it works](#how-it-works) · [Security](#security)

</div>

Hyprmate gives AI agents their own mouse, their own keyboard and a live picture inside your running
[Hyprland](https://hypr.land) session, each on its own workspace. Your mouse, keyboard and focus stay
yours: you keep working while an agent clicks and types somewhere else.

> [!NOTE]
> Status: early version for Hyprland 0.57.2. So far tested in a virtual machine and on one computer with
> AMD graphics ([report](docs/reports/hardware-radeon-780m-rx7600m.md)). [Reports](docs/hardware.md) from
> others are welcome.

## What it can do

- 🖱️ **Works in the background.** Clicks, drags, scrolls and types on a workspace that does not have to be visible.
- 👀 **Sees what it does.** A picture after every step, with close-ups in full resolution for small text.
- 🪟 **Uses your programs.** Wayland and X11 windows, menus and drop-down lists included.
- 📋 **Pastes instead of typing.** Long texts, pictures and files arrive in one step, without touching your clipboard.
- 👥 **Works in a team.** Several agents at once, each with its own workspace, coloured pointer and name.
- ✋ **Lets you go first.** If you use an agent's workspace yourself, it waits until you are done.
- 🎯 **Points things out.** With a box, a circle or an arrow on your screen.
- 🛑 **Stops at once.** One key halts all agents, without any configuration.
- 📍 **Shows up in your bar.** A symbol says who works where. A click stops all agents, its menu opens the live view.
- 🎬 **Can be watched.** Live in a window (`hyprmate view`), as a video (`hyprmate record`) or as a picture (`hyprmate shot`).

It consists of a Hyprland plugin and one program, `hyprmate`, which is an
[MCP](https://modelcontextprotocol.io) server for Claude Code and any other MCP client.

## Requirements

- Hyprland **0.57.2**, exactly this version
- Arch Linux, CachyOS or another distribution with a compiler, Rust 1.88 or newer and the Hyprland
  headers
- `ffmpeg`, only for `hyprmate record`

## Install

Choose **one** of the two ways.

> [!IMPORTANT]
> A Hyprland plugin is code that runs inside your desktop, so read it
> or trust its author first.

### As a package (Arch, CachyOS)

Installs both parts. The package is not in the AUR yet, so build it from this repository:

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/arthurforster/Hyprmate.git hyprmate
cd hyprmate/packaging
makepkg -si
```

### With hyprpm

```sh
sudo pacman -S --needed base-devel git rust hyprpm
hyprpm update
hyprpm add https://github.com/arthurforster/Hyprmate
hyprpm enable hyprmate
cargo install --locked --git https://github.com/arthurforster/Hyprmate hyprmate
```

`cargo` puts the program into `~/.cargo/bin`, which must be in your `PATH`.

## Set up

One command, in a terminal inside Hyprland:

```sh
hyprmate setup
```

It shows everything it does:

- Hyprland loads the plugin, now and at every login. For that `~/.config/hypr/hyprland.lua` gets one
  line, after a backup, which loads the new file `hyprmate.lua` next to it.
- Claude Code gets the MCP server, for all your projects. The Claude Code inside the desktop app is
  found too.
- At the end it checks the installation, names everything that is missing and how to fix it.
  `hyprmate doctor` does the same check at any time.

`hyprmate setup --dry-run` only shows the changes, `hyprmate setup --undo` takes them back.

Any other MCP client: start `hyprmate mcp` as a stdio server.

## First use

Start a new Claude Code session and ask for something:

> Use hyprmate: open a text editor on an empty workspace, write a short poem and show me the result.

> In workspace 2, look at the open window and tell me what it says.

Claude Code asks before it uses a tool until you allow it. To watch, run `hyprmate view` in a terminal,
or just switch to the workspace.

For the web, let every agent use a browser profile of its own. Otherwise the page may open in the
browser you are using:

> Use hyprmate on an empty workspace, start
> `chromium --user-data-dir=$HOME/.local/share/hyprmate/chromium` and look up the weather.

## Commands

| Command | What it does |
|---|---|
| `hyprmate setup` | Load the plugin at every login and connect Claude Code |
| `hyprmate view 2` | Watch workspace 2 live in a window, `q` closes it |
| `hyprmate record 2 -o film.mp4` | Record workspace 2 as a video |
| `hyprmate shot 2` | Save a picture of workspace 2 |
| `hyprmate status` | Show which agents are at work and where |
| `hyprmate stop`, `hyprmate resume` | Stop all agents, let them continue |
| `hyprmate doctor` | Check the installation and say how to fix what is missing |
| `hyprmate mcp` | The MCP server, started by Claude Code itself |

`hyprmate --help` lists all options.

## Stop key

**Super + Shift + Escape** stops all agents at once and releases everything they hold; pressing it again
lets them continue. The key is there as soon as the plugin is loaded, also on the lock screen.

If your own configuration already uses this combination, it stays yours and Hyprmate tells you so. Choose
another one with the option `stop_key`. In a terminal there are `hyprmate stop` and `hyprmate resume`, for
binds of your own `hl.plugin.hyprmate.stop()`, `resume()` and `toggle()`. Programs that an agent has
started keep running.

## Symbol in the bar

As long as an agent is connected, a small pointer in its colour appears in the tray of your bar. It turns
into a red stop sign while the agents are stopped. A click stops all agents or lets them continue, the menu
shows who works on which workspace and opens the live view. There is nothing to set up: `hyprmate mcp`
shows the symbol itself, and without agents it is gone. Every bar with a tray for StatusNotifierItem can
show it, for example Waybar and Noctalia. A server started with
`hyprmate mcp --no-tray` does not show it.

<details>
<summary>Bars without a tray, or a display of your own</summary>

For a bar without a tray, or a display of your own, `hyprmate status --watch --json` prints one line at
every change, in the format of a custom module of Waybar:

```json
"custom/hyprmate": {
    "exec": "hyprmate status --watch --json",
    "return-type": "json",
    "format": "agents: {text}",
    "hide-empty-text": true,
    "on-click": "hyprctl hyprmate toggle"
}
```

</details>

## Options

Plugin, in `~/.config/hypr/hyprmate.lua` or `hyprland.lua`, here with the default values:

```lua
if hl.plugin.hyprmate then
    hl.config({ plugin = { hyprmate = {
        glide_ms    = 140,  -- how long a visible agent pointer glides over 600 px, 0 = jump
        grace_ms    = 1200, -- how long an agent waits after you used its workspace
        show_cursor = 1,    -- draw the agents' pointers
        show_label  = 1,    -- with their names
        cursor_size = 26,
        stop_key    = "SUPER + SHIFT + Escape", -- "" = no key
    } } })
end
```

`hyprmate mcp` takes `--max-edge N` (longest side of the pictures, default 1568, 0 = full size),
`--quality N` (JPEG, default 80) and `--everything` (pictures with wallpaper, bars and notifications).
Smaller pictures cost fewer tokens.

<details>
<summary>If you use <code>ecosystem.enforce_permissions</code></summary>

If you have switched on `ecosystem.enforce_permissions`, the plugin and the pictures need rules (adapt
the paths if you use hyprpm and cargo), and a restart of Hyprland:

```lua
hl.permission("/usr/lib/hyprmate/hyprmate.so", "plugin", "allow")
hl.permission("/usr/bin/hyprmate", "screencopy", "allow")
```

With the second rule every program of your user can take pictures of the screen by starting `hyprmate`,
without Hyprland asking you.

</details>

## After a Hyprland update

A plugin only fits the Hyprland version it was built for. After an update Hyprland refuses to load the
old one and says so; your session is not harmed, but agents cannot work until you rebuild it:

- Package: `git pull` in the cloned folder, then `makepkg -Cfsi` in `packaging`
- hyprpm: `hyprpm update`

Then log out and in again. If the new Hyprland changed something the plugin uses, the build fails until
there is a new version of Hyprmate.

## How it works

```mermaid
flowchart LR
    You([Your mouse and keyboard]) --> Yours[Your windows]
    Agent[Claude Code or another MCP client] <-->|MCP| Driver[hyprmate mcp]
    subgraph Hyprland
        Yours
        Plugin[Hyprmate plugin] -->|own pointer and keyboard| Theirs[Windows on the agent's workspace]
    end
    Driver -->|Unix socket| Plugin
    Theirs -->|pictures| Driver
```

The plugin sends pointer and keyboard events directly to the windows of the agent's workspace, without
moving the pointer and focus of the session. It also reports when the windows have finished drawing, so
the driver takes the next picture at the right moment instead of waiting a fixed time. When nothing
happens, nothing is captured. The [protocol](docs/protocol.md) between the two parts is documented.

## Compared with other ways

| | Hyprmate | Input tools (ydotool, wtype) | Nested compositor or VM |
|---|---|---|---|
| You can keep working meanwhile | yes | no, they act on your pointer or your focused window | yes |
| Uses your open windows and logins | yes | yes | no, programs are started separately |
| Agent is isolated from your session | no | no | partly, a VM fully |
| Works with other compositors | no | yes | yes |
| Survives a Hyprland update | no, the plugin must be rebuilt | yes | yes |
| A bug can crash your session | yes, it is a plugin | no | no |

## Limitations

- **Clipboard:** an agent has its own, except in X11 programs: what it copies there replaces yours,
  and it has to type instead of pasting.
- **Drag and drop** from one application to another is not possible for agents. Dragging inside a window
  works.
- **X11 programs** share a single keyboard focus. An agent cannot type into one while you are in another
  X11 window; it has to wait.
- **The same program for you and an agent:** if both windows belong to one process, the agent loses hover
  effects when you move your mouse, and you may share one clipboard. Separate browser profiles avoid that.
- **The monitor must be on.** If it is switched off (DPMS), there are no pictures.
- **A locked session** cannot be used by agents.
- **Speed:** most of the time goes into the thinking of the AI model, not into Hyprmate. The model gets
  single pictures; the live video is for people. What Hyprmate itself costs is measured for the
  [plugin](docs/performance-plugin.md) and the [program](docs/performance-driver.md).

## Security

> [!WARNING]
> **An agent acts as you.** It can start any program with your rights and reach everything your programs
> can reach. Hyprmate is no sandbox. For tasks you do not trust, use a virtual machine or a separate user.

- **Pictures leave your computer.** Pictures of the agent's workspace, window titles and typed text go to
  your AI provider. Hyprmate itself makes no network connections.
- **Text on the screen can try to give the agent orders.** Hyprmate tells the model to treat it as data,
  but that is no guarantee. Be careful with websites and mail, and keep the confirmations of your MCP
  client switched on.
- **The plugin runs inside Hyprland.** A bug in it can crash your session.
- **The control socket** is only open to your user (mode 0600). Every program of your user can use it.

Report security problems as described in [SECURITY.md](SECURITY.md).

## More

[Protocol](docs/protocol.md) · [Testing](docs/testing.md) · [Quality](docs/quality.md) ·
[Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

License: [MIT](LICENSE).
