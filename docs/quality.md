# Quality

How Hyprmate 0.1.0 was checked before it was published, what that found, and what is still open. How to
repeat the tests is described in [testing.md](testing.md).

**Where:** an emulated x86-64 virtual machine with Arch Linux, Hyprland 0.57.2 and graphics rendered by the
processor. The human was simulated with a virtual mouse and keyboard of its own.

## Ten rounds

| # | Round | Tools | Result |
|---|---|---|---|
| 1 | Static analysis | gcc `-Wall -Wextra -Werror`, clang-tidy, cppcheck, clippy, ruff, shellcheck, actionlint, namcap | no findings left |
| 2 | Unit tests, coverage | `cargo test`, `cargo llvm-cov`, gcov | 66 of 66; 80 % of the lines of the driver, 92 % of the plugin (from round 3) |
| 3 | End to end | `tests/run.py`: human and agents at the same time | 44 of 44 |
| 4 | Real programs | GTK 4, Qt 6, Chromium, Firefox, XWayland, foot, hyprlock | all pass, part of round 3 |
| 5 | Memory safety | plugin with AddressSanitizer and UndefinedBehaviorSanitizer | all 44 tests, no report; two of them failed once and passed when repeated, because the slowed-down machine was too busy to deliver a picture in time |
| 6 | Random input | malformed commands from 40 seeds, with the sanitizers | no crash, no report |
| 7 | Endurance | three agents and a human at once, 25 minutes, about 1 500 random commands | nothing unexpected; open files 93 before and after; Hyprland's private memory grew from 101 to 116 MB in the first minutes, then stayed between 112 and 120 MB |
| 8 | Performance | perf, callgrind, heaptrack, strace, time per command | [plugin](performance-plugin.md), [driver](performance-driver.md) |
| 9 | Security | review of the attack surface, cargo-deny (advisories, licences), gitleaks over the whole history | findings fixed; no known vulnerable dependency, no secret |
| 10 | Independent reviews, installation | four reviews by reviewers who had not written the code; package built from a fresh clone, installed and tested | findings fixed, see below; five tests with the installed package pass |

Rounds 1 to 6 were repeated after the changes that followed the first run on a real computer; the coverage was
not measured again. Round 7 ran before the changes that followed the third review.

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
- A server without a usable D-Bus could keep all others from showing the symbol in the bar.

## On a real computer

The [first run](reports/hardware-radeon-780m-rx7600m.md) outside the virtual machine, on a laptop with AMD graphics
and a monitor at scale 1.6, passed 36 of 39 tests, without a crash. What became of the other three:

- `human_drives_in`: a mistake in the test, which ignored the scale. Fixed; the whole suite now also runs at
  scale 1.6 in the virtual machine, and a new test, `mixed_monitors`, uses three more monitors with different
  scales.
- `viewer`: a mistake in the test as well. It needed about 20 s to look through one picture of 2560x1600, longer
  than it waits for the right one. Now it takes 5 ms.
- `chromium`: a mistake in the test. Chromium asked the keyring of the desktop for its passwords, and the
  keyring's window took the focus of the simulated human. The test now starts Chromium without a keyring.

In the second run `viewer` hung once more, because ffmpeg in the test wanted to read from the console and was
stopped by the system. The test no longer lets it. `hyprmate record` is not affected: its ffmpeg reads the pictures
from a pipe, which was checked on a terminal. After that all four tests in question had passed on the real
computer except `chromium`, whose correction has only run in the virtual machine.

The measurements led to two improvements: recording costs about half as much, and `scroll` after Return no longer
waits for menus in a terminal: 21 ms instead of 267 ms. While testing that, clicks turned out to get lost directly
after a choice in a drop-down list of Chromium on a slow machine. The pointer now waits until the list is gone.

Then it was used for real: a Claude Code session wrote a list into a text editor on workspace 2 while the user went
on working on workspace 1, without a jump of the pointer, a lost focus or a stutter. In a second trial the user installed the package, ran
`hyprmate setup` and tried the stop key and the symbol in Noctalia, with its click and its menu. They reported that
all of it worked.

## Pasting, after 0.1.0

The action `paste` came out of everyday use: typing a long prompt took about 20 s in a chat in the browser. It was
checked with a terminal, GTK 4, Chromium and Firefox: 4 000 lines of text, a PNG, a JPEG and a PDF, each time with the
human's clipboard unchanged afterwards. The tests for it, the random commands and the tests for the clipboard also ran
with the sanitizers, as did a program that asks for the clipboard 25 times and never reads it: no report, and all
files were closed afterwards.

While testing that, a Return right after pasting turned out to arrive before the text in programs that insert it
later. Pasting now waits until the program has drawn.

## What is not checked

- **Several real monitors**, high refresh rates on more than one, HDR, graphics cards other than AMD. Monitors
  with different scales and a turned one are tested, but simulated. [hardware.md](hardware.md) has a script for
  real ones; reports are welcome.
- Installation with **hyprpm** from GitHub. It was tested with a copy of the repository on the same computer:
  hyprpm built the plugin, loaded it into Hyprland, and it passed three end-to-end tests.
- The symbol in **bars other than Waybar, Noctalia and a plain Quickshell bar**.
- **Input methods** (fcitx, ibus), touch screens and tablets together with an agent.
- A real **Claude Code** as the MCP client has only had two short trials so far. The tests speak the same protocol to
  `hyprmate mcp`.

## Known gaps

- If the human changes to a workspace at the very moment an agent claims it, the agent learns that it is in
  use only with the next event.
- A window that a background service opens for an agent's program without saying which window it belongs to
  appears on the human's workspace and may take the focus. The password prompt of the keyring is one. File
  dialogs name their window and go to the agent.
- A picture that is already being taken when the human presses stop is still delivered.
- The window of `hyprmate view` is tested end to end only, not with unit tests.
