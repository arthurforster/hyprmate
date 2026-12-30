# Performance of the plugin

What the Hyprland plugin costs, how that was measured, and what was changed because of it. The Rust part
has [its own page](performance-driver.md).

**Machine:** an emulated x86-64 virtual machine (QEMU without KVM) with Arch Linux, Hyprland 0.57.2 and
graphics rendered by the processor. Everything is far slower there than on a real computer, so times say
little; shares, counts and comparisons are what to look at.

**Not measured here:** a real graphics card, see the [report](reports/hardware-radeon-780m-rx7600m.md) of one; a
Raspberry Pi.

**Load:** one agent on a hidden workspace types into a terminal, moves, clicks, scrolls and asks for
information, 20 to 100 rounds of seven commands.

## Five profilers

| Tool | Question | Answer |
|---|---|---|
| perf | Which share of Hyprland's processor time is the plugin? | under 0.2 %; nearly everything is drawing |
| callgrind | How much work is a command? | 76 000 instructions before, **45 000** now |
| heaptrack | Who allocates memory? | fewer than 50 small allocations per command, timers and connecting included, most of them in libwayland while it sends events; once 11 000 for building the keymap (measured before the changes below) |
| strace | What happens when nothing happens? | nothing, see below |
| Latency per command (`time.perf_counter`) | How long does an agent wait? | see below |

callgrind also counts what the plugin calls in Hyprland and in libraries.

| Finding | Change |
|---|---|
| 40 % of the work: before typing, a checksum over the whole keymap of the application (about 50 KB) | a short tag marks the agent's keymap; checking it takes 190 instructions instead of 54 000 |
| A list of the agents was allocated for every event, also for each movement of the human's mouse | walked in place, no allocation |
| `strace` showed hundreds of searches for the graphics card per second | not the plugin: Hyprland's graphics layer (Aquamarine) does it once per drawn frame in this VM, also without the plugin |

## Idle

System calls of the whole Hyprland process in 10 seconds in which nothing happens:

| | Calls |
|---|---|
| Without the plugin | 130 |
| Plugin loaded, no agent | 92 |
| Three agents connected, one with a window | 118 |

The differences are chance. The plugin has no timer that runs all the time: it wakes up when a window
draws, a command arrives or something on the screen moves.

## Time per command

Median and 95th percentile in the VM, 60 rounds:

| Command | Median | 95 % | Of it on purpose |
|---|---|---|---|
| `info` | 1.2 ms | 1.9 ms | 0 |
| `windows` | 0.9 ms | 1.2 ms | 0 |
| `type` (17 characters) | 4.9 ms | 6.6 ms | 0 to 3 ms |
| `move` | 9.3 ms | 10 ms | 7 to 8 ms |
| `click` | 20 ms | 21 ms | about 19 ms |

The waits on purpose give programs the chance to notice the pointer before the button goes down, as they
would with a hand. Browsers ignore the pointer until a drop-down list is gone and for a moment longer, so the
pointer waits for that too: until 0.1 s after a popup has closed, and 0.25 s after Return, Escape or Space in
windows with visible subsurfaces, such as Firefox, where nothing tells whether a list was open. Other windows no longer
wait: the hardware report showed 267 ms for `scroll` in a terminal for this reason. `key` and `scroll` came right after commands that made the terminal draw, so they
mostly measured the slow drawing of the VM and are left out.

## Good to know

Hyprland repaints the area of a hidden window on the visible monitor when that window uses the background
blur protocol, as the terminal `foot` does. This costs graphics time while an agent works in such a
window. It happens without the plugin as well.
