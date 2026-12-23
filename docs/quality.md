# Quality

How Hyprmate 0.1.0 was checked before it was published, what that found, and what is still open. How to
repeat the tests is described in [testing.md](testing.md).

**Where:** an emulated x86-64 virtual machine with Arch Linux, Hyprland 0.57.2 and graphics rendered by the
processor. The human was simulated with a virtual mouse and keyboard of its own.

## Ten rounds

| # | Round | Tools | Result |
|---|---|---|---|
| 1 | Static analysis | gcc `-Wall -Wextra -Werror`, clang-tidy, cppcheck, clippy, ruff, shellcheck, actionlint, namcap | no findings left |
| 2 | Unit tests, coverage | `cargo test`, `cargo llvm-cov`, gcov | 47 of 47; 80 % of the lines of the driver, 92 % of the plugin (from round 3) |
| 3 | End to end | `tests/run.py`: human and agents at the same time | 39 of 39 |
| 4 | Real programs | GTK 4, Qt 6, Chromium, Firefox, XWayland, foot, hyprlock | all pass, part of round 3 |
| 5 | Memory safety | plugin with AddressSanitizer and UndefinedBehaviorSanitizer | all 39 tests, no report |
| 6 | Random input | malformed commands from 40 seeds, with the sanitizers | no crash, no report |
| 7 | Endurance | three agents and a human at once, 25 minutes, about 1 500 random commands | nothing unexpected; open files 93 before and after; Hyprland's private memory grew from 101 to 116 MB in the first minutes, then stayed between 112 and 120 MB |
| 8 | Performance | perf, callgrind, heaptrack, strace, time per command | [plugin](performance-plugin.md), [driver](performance-driver.md) |
| 9 | Security | review of the attack surface, cargo-deny (advisories, licences), gitleaks over the whole history | findings fixed; no known vulnerable dependency, no secret |
| 10 | Independent reviews, installation | three reviews by reviewers who had not written the code; package built from a fresh clone, installed and tested | findings fixed, see below; five tests with the installed package pass |

Rounds 1 to 6 were repeated after the last change to the code. Round 7 ran before the changes that followed the
third review.

The code, the tests and the reviews were made by AI agents.

## What the rounds found

The more interesting mistakes, all fixed and most of them with a test:

- The first review made Hyprland crash in two ways, with errors in a timer and while loading. Every entry point
  into the plugin now catches errors.
- A window the human moved away from an agent still got the end of the agent's drag.
- Programs started by the human in a terminal that an agent had opened appeared on the agent's workspace.
- What an agent copied replaced the human's clipboard, and pasting did not work reliably.
- Text got lost in Qt programs directly after a change of the window, and in all programs while a menu was
  still closing.
- In Firefox, clicks and scrolling directly after a choice in a drop-down list got lost.
- If the window an agent typed into was closed, the text could go into the next one. Now it is an error.
- A click of an agent could count as a click of the human when a program asked Hyprland for the focus.
- Stop did not survive reloading the plugin.
- Window titles were visible to agents while the screen was locked.

## What is not checked

- **A real graphics card**, several real monitors, high refresh rates, HDR. [hardware.md](hardware.md) has a
  script for that; reports are welcome. The script itself was tried in the virtual machine.
- **With Hyprland's default effects** (blur, shadows, animations) the virtual machine was too slow to take
  pictures in time: Hyprland itself needed seconds to answer. The tests that need no picture pass with them.
- Installation with **hyprpm**. The package and the plain build are tested.
- **Input methods** (fcitx, ibus), touch screens and tablets together with an agent.
- A real **Claude Code** as the MCP client. The tests speak the same protocol to `hyprmate mcp`.

## Known gaps

- If the human changes to a workspace at the very moment an agent claims it, the agent learns that it is in
  use only with the next event.
- A picture that is already being taken when the human presses stop is still delivered.
- The window of `hyprmate view` is tested end to end only, not with unit tests.
