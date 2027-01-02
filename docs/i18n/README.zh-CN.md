<div align="center">

<img src="../assets/logo.svg" width="112" alt="">

# Hyprmate

**让 AI 智能体在你的 [Hyprland](https://hypr.land) 会话中拥有自己的鼠标和键盘。<br>你的鼠标和键盘始终空闲。**

[![CI](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/arthurforster/Hyprmate/actions/workflows/ci.yml)
[![Hyprland 0.57.2](https://img.shields.io/badge/Hyprland-0.57.2-89b4fa)](#系统要求)
[![MCP](https://img.shields.io/badge/MCP-server-ff7a45)](https://modelcontextprotocol.io)
[![MIT](https://img.shields.io/badge/license-MIT-3ecf8e)](../../LICENSE)

[English](../../README.md) · [Deutsch](README.de.md) · [Español](README.es.md) ·
[Français](README.fr.md) · [Português](README.pt-BR.md) · [Русский](README.ru.md) ·
**简体中文** · [日本語](README.ja.md)

<img src="../assets/demo.webp" width="860" alt="你在写代码，同时智能体在另一个工作区填写表单，并在一个小窗口中实时显示">

你在写代码，同时智能体在工作区 2 规划旅行，画面由 `hyprmate view` 实时显示。<br>在虚拟机中逐帧拍摄，因此速度并非真实速度。

[安装](#安装) · [初次使用](#初次使用) · [命令](#命令) · [选项](#选项) · [工作原理](#工作原理) · [安全](#安全)

</div>

Hyprmate 让 AI 智能体在你正在运行的 [Hyprland](https://hypr.land) 会话中拥有自己的鼠标、自己的键盘和实时画面，每个智能体各用一个工作区。你的鼠标、键盘和焦点始终归你：智能体在别处点击和打字时，你可以照常工作。

*本文为译文，以英文版为准。*

> [!NOTE]
> 状态：早期版本，适用于 Hyprland 0.57.2。目前已在虚拟机和一台使用 AMD 显卡的电脑上测试（[报告](../reports/hardware-radeon-780m-rx7600m.md)）。欢迎提供其他环境的[测试报告](../hardware.md)。

## 功能

- 🖱️ **在后台工作**：点击、拖动、滚动和输入，所在的工作区不必可见。
- 👀 **看得见自己的操作**：每一步之后都有一张截图，遇到小字还有全分辨率的局部截图。
- 🪟 **使用你的程序**：支持 Wayland 和 X11 窗口，包括菜单和下拉列表。
- 📋 **直接粘贴，无需逐字输入**：长文本、图片和文件一步到位，不会动用你的剪贴板。
- 👥 **可以多个协作**：多个智能体同时运行，各有自己的工作区、彩色指针和名称。
- ✋ **让你优先**：如果你自己使用了某个智能体的工作区，它会等你用完再继续。
- 🎯 **为你指出内容**：在屏幕上用方框、圆圈或箭头标出。
- 🛑 **立即停止**：一个按键即可停止所有智能体，无需任何配置。
- 📍 **显示在状态栏中**：图标显示谁在哪里工作。单击可停止所有智能体，菜单可打开实时画面。
- 🎬 **可以观看**：在窗口中实时观看（`hyprmate view`）、录制成视频（`hyprmate record`）或保存截图（`hyprmate shot`）。

它由一个 Hyprland 插件和一个程序 `hyprmate` 组成。后者是一个 [MCP](https://modelcontextprotocol.io) 服务器，可用于 Claude Code 和其他任何 MCP 客户端。

## 系统要求

- Hyprland **0.57.2**，必须正好是这个版本
- Arch Linux、CachyOS 或其他发行版，需要有编译器、Rust 1.88 或更新版本以及 Hyprland 头文件
- `ffmpeg`，仅 `hyprmate record` 需要

## 安装

以下两种方式**只选一种**。

> [!IMPORTANT]
> Hyprland 插件是在你的桌面内部运行的代码，所以请先阅读它的代码，或者确认你信任它的作者。

### 通过软件包安装（Arch、CachyOS）

这种方式会安装上述两个部分。软件包尚未进入 AUR，因此需要从本仓库构建：

```sh
sudo pacman -S --needed base-devel git
git clone https://github.com/arthurforster/Hyprmate.git hyprmate
cd hyprmate/packaging
makepkg -si
```

### 使用 hyprpm

```sh
sudo pacman -S --needed base-devel git rust hyprpm
hyprpm update
hyprpm add https://github.com/arthurforster/Hyprmate
hyprpm enable hyprmate
cargo install --locked --git https://github.com/arthurforster/Hyprmate hyprmate
```

`cargo` 会把程序安装到 `~/.cargo/bin`，该目录必须在你的 `PATH` 中。

## 设置

只需一条命令，在 Hyprland 内的终端中运行：

```sh
hyprmate setup
```

它会显示自己所做的一切：

- Hyprland 会立即加载插件，并在每次登录时加载。为此，它会先备份，再在 `~/.config/hypr/hyprland.lua` 中加入一行，用来加载同目录下的新文件 `hyprmate.lua`。
- 为 Claude Code 注册 MCP 服务器，对你的所有项目生效。桌面应用内置的 Claude Code 也能找到。
- 最后检查安装情况，指出缺少什么以及如何解决。随时可以用 `hyprmate doctor` 进行同样的检查。

`hyprmate setup --dry-run` 只显示将要做的更改，`hyprmate setup --undo` 会撤销这些更改。

其他任何 MCP 客户端：将 `hyprmate mcp` 作为 stdio 服务器启动。

## 初次使用

新开一个 Claude Code 会话，然后提出要求：

> 用 hyprmate 在一个空工作区里打开文本编辑器，写一首短诗，然后给我看结果。

> 看看工作区 2 里打开的窗口，告诉我上面写了什么。

Claude Code 每次使用工具前都会询问，直到你允许为止。想旁观的话，可以在终端中运行 `hyprmate view`，或者直接切换到那个工作区。

要上网时，请让每个智能体使用自己单独的浏览器配置文件，否则网页可能会在你正在使用的浏览器中打开：

> 用 hyprmate 在一个空工作区里启动 `chromium --user-data-dir=$HOME/.local/share/hyprmate/chromium`，查一下天气。

## 命令

| 命令 | 作用 |
|---|---|
| `hyprmate setup` | 每次登录时加载插件，并连接 Claude Code |
| `hyprmate view 2` | 在窗口中实时观看工作区 2，按 `q` 关闭 |
| `hyprmate record 2 -o film.mp4` | 把工作区 2 录制成视频 |
| `hyprmate shot 2` | 保存工作区 2 的截图 |
| `hyprmate status` | 显示哪些智能体在工作以及在哪里 |
| `hyprmate stop`, `hyprmate resume` | 停止所有智能体、让它们继续 |
| `hyprmate doctor` | 检查安装，并说明如何修复缺少的部分 |
| `hyprmate mcp` | MCP 服务器，由 Claude Code 自行启动 |

`hyprmate --help` 会列出所有选项。

## 停止键

**Super + Shift + Escape** 会立即停止所有智能体，并松开它们按住的一切；再按一次则允许它们继续。插件一加载，该快捷键即可使用，在锁屏界面上也有效。

如果你自己的配置已经使用了这个组合键，它仍归你使用，Hyprmate 会提示你。可以用选项 `stop_key` 换成别的组合键。在终端中可以使用 `hyprmate stop` 和 `hyprmate resume`；自定义快捷键可以使用 `hl.plugin.hyprmate.stop()`、`resume()` 和 `toggle()`。智能体已经启动的程序会继续运行。

## 状态栏图标

只要有智能体处于连接状态，状态栏的托盘中就会出现一个与它颜色相同的小指针。智能体被停止时，它会变成红色的停止标志。单击图标可以停止所有智能体，或让它们继续；菜单会显示谁在哪个工作区工作，并可打开实时画面。无需任何设置：`hyprmate mcp` 会自己显示图标，没有智能体时图标就会消失。任何带有 StatusNotifierItem 托盘的状态栏都可以显示它，例如 Waybar 和 Noctalia。用 `hyprmate mcp --no-tray` 启动的服务器不会显示图标。

<details>
<summary>没有托盘的状态栏，或你自己的显示组件</summary>

对于没有托盘的状态栏，或者你自己的显示组件，`hyprmate status --watch --json` 会在每次变化时输出一行，格式与 Waybar 的自定义模块一致：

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

## 选项

插件选项写在 `~/.config/hypr/hyprmate.lua` 或 `hyprland.lua` 中，以下为默认值：

```lua
if hl.plugin.hyprmate then
    hl.config({ plugin = { hyprmate = {
        glide_ms    = 140,  -- 可见的智能体指针滑过 600 px 所用的时间，0 = 直接跳到目标位置
        grace_ms    = 1200, -- 你使用智能体的工作区之后，它等待多久
        show_cursor = 1,    -- 绘制智能体的指针
        show_label  = 1,    -- 同时显示它们的名称
        cursor_size = 26,
        stop_key    = "SUPER + SHIFT + Escape", -- "" = 不设快捷键
    } } })
end
```

`hyprmate mcp` 支持 `--max-edge N`（截图最长边，默认 1568，0 = 原始大小）、`--quality N`（JPEG 质量，默认 80）和 `--everything`（截图中包含壁纸、状态栏和通知）。截图越小，消耗的 token 越少。

<details>
<summary>如果你启用了 <code>ecosystem.enforce_permissions</code></summary>

如果你启用了 `ecosystem.enforce_permissions`，插件和截图都需要相应的规则（如果使用 hyprpm 和 cargo，请调整路径），并且需要重启 Hyprland：

```lua
hl.permission("/usr/lib/hyprmate/hyprmate.so", "plugin", "allow")
hl.permission("/usr/bin/hyprmate", "screencopy", "allow")
```

加入第二条规则后，你的用户下的任何程序都可以通过启动 `hyprmate` 截取屏幕，而 Hyprland 不会询问你。

</details>

## Hyprland 更新之后

插件只适用于构建时所针对的 Hyprland 版本。更新之后，Hyprland 会拒绝加载旧插件并给出提示。你的会话不会受损，但在重新构建插件之前，智能体无法工作：

- 软件包：在克隆的目录中运行 `git pull`，然后在 `packaging` 中运行 `makepkg -Cfsi`
- hyprpm：`hyprpm update`

然后注销并重新登录。如果新版 Hyprland 改动了插件所用到的部分，构建会一直失败，直到 Hyprmate 发布新版本。

## 工作原理

```mermaid
flowchart LR
    You([你的鼠标和键盘]) --> Yours[你的窗口]
    Agent[Claude Code 或其他 MCP 客户端] <-->|MCP| Driver[hyprmate mcp]
    subgraph Hyprland
        Yours
        Plugin[Hyprmate 插件] -->|自己的指针和键盘| Theirs[智能体工作区中的窗口]
    end
    Driver -->|Unix 套接字| Plugin
    Theirs -->|截图| Driver
```

插件把指针和键盘事件直接发送给智能体工作区中的窗口，不会移动会话本身的指针和焦点。它还会报告窗口何时绘制完毕，这样驱动程序就能在合适的时机截取下一张图，而不是等待固定的时间。没有任何变化时，就不会截图。两部分之间的[协议](../protocol.md)有文档说明（英文）。

## 与其他方式的比较

| | Hyprmate | 输入工具（ydotool、wtype） | 嵌套合成器或虚拟机 |
|---|---|---|---|
| 你可以同时继续工作 | 是 | 否，它们操作的是你的指针或你当前聚焦的窗口 | 是 |
| 能使用你已打开的窗口和登录状态 | 是 | 是 | 否，程序需要另外启动 |
| 智能体与你的会话隔离 | 否 | 否 | 部分隔离，虚拟机则完全隔离 |
| 支持其他合成器 | 否 | 是 | 是 |
| Hyprland 更新后仍可用 | 否，必须重新构建插件 | 是 | 是 |
| 出现 bug 时可能导致你的会话崩溃 | 是，因为它是插件 | 否 | 否 |

## 限制

- **剪贴板**：智能体有自己的剪贴板，但 X11 程序除外：它在那里复制的内容会替换你的剪贴板，而且只能逐字输入，不能粘贴。
- **拖放**：智能体无法把内容从一个应用程序拖放到另一个应用程序。在同一窗口内拖动则可以。
- **X11 程序**共用同一个键盘焦点。当你在另一个 X11 窗口中时，智能体无法向 X11 程序输入文字，只能等待。
- **你和智能体使用同一个程序**：如果两个窗口属于同一个进程，你移动鼠标时，智能体那边的悬停效果就会消失，而且你们可能共用一个剪贴板。使用各自独立的浏览器配置文件可以避免这种情况。
- **显示器必须开启**。如果显示器已关闭（DPMS），就没有截图。
- **已锁定的会话**：智能体无法使用。
- **速度**：大部分时间花在 AI 模型的思考上，而不是 Hyprmate 上。模型得到的是单张截图，实时视频是给人看的。Hyprmate 自身的开销有实测数据，分别见[插件](../performance-plugin.md)和[程序](../performance-driver.md)（英文）。

## 安全

> [!WARNING]
> **智能体以你的身份行事**。它可以用你的权限启动任何程序，也能访问你的程序所能访问的一切。Hyprmate 不是沙箱。对于你不信任的任务，请使用虚拟机或单独的用户账户。

- **截图会离开你的电脑**。智能体工作区的截图、窗口标题和输入的文字都会发送给你的 AI 服务提供商。Hyprmate 本身不会建立任何网络连接。
- **屏幕上的文字可能会试图向智能体下达指令**。Hyprmate 会告诉模型把这些文字当作数据处理，但这无法保证一定有效。请谨慎对待网站和邮件，并让你的 MCP 客户端的确认提示保持开启。
- **插件在 Hyprland 内部运行**。插件中的 bug 可能导致你的会话崩溃。
- **控制套接字**只对你的用户开放（权限 0600）。你的用户运行的任何程序都可以使用它。

如需报告安全问题，请按照 [SECURITY.md](../../SECURITY.md)（英文）中的说明进行。

## 更多

以下均为英文：[协议](../protocol.md) · [测试](../testing.md) · [质量](../quality.md) ·
[参与贡献](../../CONTRIBUTING.md) · [更新日志](../../CHANGELOG.md)

许可证：[MIT](../../LICENSE)。
