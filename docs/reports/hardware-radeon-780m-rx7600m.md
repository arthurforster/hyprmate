# Hardware test: Radeon 780M and Radeon RX 7600M class (Navi 33)

The first run of [hardware.md](../hardware.md) on a real computer instead of the virtual machine. The tests ran
as the user `hyprmate-test` on a console of its own. Claude Code did not run any test in the owner's session.
It found the causes below by reading the report and the code.

> Added later: `viewer` was a mistake in the test and had passed in the virtual machine before. What became of
> the three failures and the measurements is in [quality.md](../quality.md#on-a-real-computer).

**Result:** 36 of 39 tests pass. One failure is a fault in the test. The other two need a run that collects
more evidence.

## System

| | |
|---|---|
| Hyprmate | commit `6263e37` (branch `claude/funny-dijkstra-8t6yqr`) |
| Hyprland | 0.57.2, commit `11cbc6c` |
| Distribution, kernel | CachyOS, Linux 7.3.10-1-cachyos |
| Processor | AMD Ryzen 9 7940HS |
| Graphics | two GPUs, both with `amdgpu`: integrated Radeon 780M (Phoenix1) and discrete Navi 33 (Radeon RX 7600/7600M XT/7700S class); Mesa 26.3.2 |
| Monitor | one, internal eDP, 2560×1600 at 165 Hz, **scale 1.6**, XRGB8888, no VRR |
| Programs | Firefox 162.0.1, foot 1.29.0, xterm 414, FeatherPad 1.6.4, Qt 6.12.1 Wayland, hyprlock 0.9.8, Chromium 159.0 |

`doctor`: all checks ok (plugin answers, workspace capture available, ffmpeg found).

The virtual machine differed in three ways: it had no graphics card, it ran at scale 1, and it had one GPU.

## Measurements

Commands to the plugin:

| Command | Median | 95 % below |
|---|---:|---:|
| info | 0.20 ms | 0.97 ms |
| windows | 0.13 ms | 0.24 ms |
| move | 8.65 ms | 9.11 ms |
| click | 19.17 ms | 19.76 ms |
| type | 4.11 ms | 4.67 ms |
| key | 10.71 ms | 12.07 ms |
| scroll | 266.65 ms | 267.70 ms |

The whole chain, from the MCP call to the picture in the answer:

| | Median | 95 % below |
|---|---:|---:|
| act: type, with picture | 85.90 ms | 87.64 ms |
| look: nothing new | 12.22 ms | 13.19 ms |

- 10 s without work: Hyprland 0.00 s CPU, hyprmate 0.00 s CPU.
- Video of a workspace that changes all the time, 60 fps for 10 s: after 9 s, hyprmate had used 7.42 s CPU
  and Hyprland 3.00 s. The file has 600 frames in 10.0 s, 583 of them new pictures.

The commands of a first, invalid run (see below) gave the same times within a few percent.

## Results

36 ok, 3 failed. No crash and no crash report.

| Test | Result | Time |
|---|---|---:|
| hidden_workspace, same_application, many_characters, toolkit, shared_pointer | ok | |
| **human_drives_in** | **FAIL** | 9.5 s |
| human_takes_window, clipboard, drag_and_drop | ok | |
| **chromium** | **FAIL** | 11.3 s |
| firefox | ok | 6.8 s |
| qt, locked, x11, x11_focus, x11_two_agents, window_dies, whose_window, monitor_unplugged, fullscreen_human, human_first, disconnect, two_agents, stop_and_resume, held_key, last_words, two_scripts, text_stays, capital_letters, late_menu, watching, errors, garbage, never_reads, limits, reload_plugin, second_copy, program | ok | |
| **viewer** | **FAIL** | 16.6 s |

The tests that failed in the virtual machine before the last fixes pass here: `firefox`, `locked` and
`hidden_workspace`.

## Causes

### human_drives_in: the test, at a scale other than 1 (certain)

```
assert not ok and reply["code"] == "busy", reply
AssertionError: {}
```

The test computes the simulated human's mouse position in `at()` (`tests/run.py:333`). It divides the
window's position by `m["width"]` and `m["height"]`, but those are monitor pixels, while `c["at"]` and
`c["size"]` are logical coordinates. The simulated mouse spans the logical layout. At scale 1.6 every point
therefore lands at 1/1.6 of its distance from the top left corner. The human's click meant for "window 1"
lands in another window, so the agent's drag is never interrupted. The plugin rightly answers with success
(`{}`) and not with `busy`.

`hidden_workspace` at `tests/run.py:204` already does it right: `m["width"] / m["scale"]`. The fix is the
same division in `at()`. It is a fault in the test, not in Hyprmate. The tests that use fixed fractions
(`0.5, 0.5`) are not affected.

### chromium: the human's line did not arrive (probable, not proven)

```
AssertionError: human: wanted 'human types\n', got ''
```

Everything the agent did in Chromium worked: text, button, both choices of the drop-down, scrolling while it
closed, trusted events. Only the human's terminal received nothing. It runs `cat` on a terminal in line mode,
so `''` means that the human's Return never arrived there. It may have been the whole line.

The human types `types\n` while the agent's native drop-down is open in Chromium. Unlike Firefox, Chromium
opens it as a real `xdg_popup` with a grab. The plugin stops that grab only for popups it has already wrapped
(`CManager::wrapPopups`, called on `view.create`, `plugin/src/manager.cpp:531`). If a grab reaches Hyprland
unwrapped, or `causedByAgent` decides it was the human's, then it grabs the one seat. The human's keyboard
then goes to the hidden Chromium menu instead of the terminal. Firefox passes the same steps because its list
is not a real popup. The more likely trigger here is the faster hardware, which changes the order of the
popup's requests. Fractional scale 1.6 could also play a part.

Not proven, because Hyprland's log of the test user is not readable from outside, and the test does not
record where the human's keys went. To decide it, run `tests/run.py chromium` alone in the test session with
Hyprland's debug log switched on, and see whether a seat grab of Chromium appears while the drop-down is open.

### viewer: no green picture from `hyprmate shot` (open)

```
until(lambda: shot().share(green) > 0.8, "the window in the picture")
AssertionError: timeout: the window in the picture
```

`hyprmate shot 2 -o -` delivered pictures, because `check=True` did not complain. But for 6 s none of them
was at least 80 % the window's green.

Capturing hidden workspaces works on this computer in general:
- `program` passes. Its agent sees its red window on a hidden workspace in more than 80 % of the picture of
  `look`.
- The latency measurement gets pictures in 86 ms.
- The video has 583 new pictures.

`look` and `shot` use the same capture (`capture::open`). The difference: `look` reuses one capture session
and asks again and again, while `shot` opens a new session for a single first frame each time. Two
explanations fit:

1. The first frame of a fresh capture session of a hidden workspace does not yet show the window on this
   hardware, with two GPUs and fractional scale. Each new `shot` then sees the same state.
2. At scale 1.6, the PNG of `shot` has the monitor's size in pixels, but the workspace is drawn into it at
   logical size. The window then covers only part of the picture, as in `human_drives_in`. `look` would
   not notice, because it crops and scales.

In the virtual machine `viewer` failed for another reason: it was too slow to draw. So it has never passed
anywhere yet. To decide between the two explanations, keep the PNG of a failed `shot` and compare its size
and content, once with `scale = 1` and once with `scale = "auto"`.

## Notes on the procedure

- **A first run was invalid.** The owner went back to their own session with Ctrl+Alt+F1 while the test ran.
  `/dev/uinput` carries the udev tag `uaccess` here. With every switch of the console, systemd-logind gives
  the device's access to the user of the active console and takes away the right `setup` had set with
  `setfacl`. The tests then stopped with `PermissionError: '/dev/uinput'`, and the background session drew no
  more pictures. In the second run the owner stayed on the console, and `uaccess` gave `hyprmate-test` access
  without `setup`'s right. [hardware.md](../hardware.md) should say plainly that the console must stay in
  front until the text console is back, even if nothing seems to happen for minutes.
- `hyprland-output.txt` contains only xkbcomp warnings about keycodes above 255 from the simulated devices,
  and at the end `could not connect to wayland server` from a program that started after Hyprland had
  ended. Nothing points to a fault.
