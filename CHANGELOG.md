# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Pasting (`act` with the action `paste`): a long text, a picture or any other file reaches a program in one step,
  for example a prompt or a photo in a chat. Line breaks do not send the message, and your clipboard stays as it is.

## [0.1.0] - 2026-12-30

The first version, for Hyprland 0.57.2.

### Added

- Hyprland plugin: a pointer, keyboard and clipboard of its own for every agent, bound to one workspace, visible or
  not, with priority for the user
- A stop key, Super + Shift + Escape, that is there without any configuration (option `stop_key`)
- `hyprmate setup`: loads the plugin at every login and connects Claude Code, also the one inside the desktop app;
  `--dry-run` shows the changes, `--undo` takes them back
- `hyprmate mcp`: MCP server with the tools `attach`, `look`, `act`, `launch`, `windows`, `annotate`,
  `detach` and `status`
- `hyprmate view`, `record` and `shot`: live window, video and picture of a workspace
- A symbol in the tray of the bar while agents are connected: a click stops them or lets them continue, the menu
  shows who works where and opens the live view
- `hyprmate status`, `stop`, `resume` and `doctor`; `hyprmate status --watch --json` for bars
