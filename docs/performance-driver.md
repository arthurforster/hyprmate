# Performance of the driver

What `hyprmate` (the Rust part) costs, how that was measured, and what was changed because of it.
"Before" is the state before this work, with `fast_image_resize` and `jpeg-encoder`.

**Machine:** virtual machine with 4 shared cores of an Intel Xeon at 2.3 GHz (AVX2), Linux 6.18, Arch
Linux, Rust 1.100. Other jobs ran at the same time (load 5 to 10), so times are medians and vary by about
10 %. Instruction and allocation counts do not depend on the load.

**Not measured here:** a real graphics card (see the [report](reports/hardware-radeon-780m-rx7600m.md) of
one), a real Raspberry Pi. Except where it says "VM", the plugin is a stand-in and the pictures are synthetic:
the time Hyprland needs is not in these numbers.

## Making a picture

Scale (2560x1440 to 1568x882 only), encode, choose JPEG or PNG. Milliseconds, median, `examples/bench.rs`.

| Picture | Size | 1 core before | 1 core now | 4 cores before | 4 cores now |
|---|---|---|---|---|---|
| Desktop full of small text and photos | 1280x720 | 9.2 | 4.2 | 4.5 | 2.7 |
| | 2560x1440 | 16.9 | 10.8 | 9.1 | 5.4 |
| Browser page | 1280x720 | 7.9 | 0.9 | 4.7 | 0.5 |
| | 2560x1440 | 15.3 | 3.6 | 9.4 | 1.6 |
| Terminal, nearly empty | 1280x720 | 7.8 | 0.7 | 4.9 | 0.5 |
| | 2560x1440 | 14.4 | 3.2 | 8.7 | 1.6 |
| Close-up 640x480 of the full desktop | | 4.3 | 2.0 | 2.4 | 1.5 |

Scaling for the viewer (to 960x540) takes 0.7 to 1.2 ms from 1280x720 (before 1.8). From 2560x1440 it takes
1.6 ms for simple pictures (before 2.9), but for the full desktop it is **not faster**: 3.0 against 2.7 ms.

The gain comes from an own scaler and JPEG encoder (`scale.rs`, `jpeg.rs`, about 500 lines) that work on
bands of 64 rows and take a short way for areas of one colour. Quality against the encoder of Pillow at the
same setting: equal within 0.1 dB, files of equal size or slightly smaller (six cases).

## The symbol in the bar

It speaks D-Bus itself (`dbus.rs`, about 450 lines without tests). The usual library, zbus, was tried first: it
adds about 80 packages and 2.3 MB, more than the whole program had. The own code adds 0.1 MB. Its one
thread starts with the first agent and sleeps until something changes or the bar asks. While no agent is
connected, there is no connection to D-Bus.

## Five profilers

| Tool | What | Before | Now |
|---|---|---|---|
| callgrind | instructions per picture, 2560x1440: full desktop / page | 248 M / 238 M | 142 M / 56 M |
| callgrind | instructions per `act` (click, type, picture) | 215 M | 123 M |
| DHAT | allocations per `act` | 8994 | 140 |
| DHAT | bytes allocated per `act` | 2.47 MB | 0.34 MB |
| heaptrack | allocations, 41 against 1 `act`, per `act` | 8977 | 139 |
| massif | peak heap (14.7 MB of it are the synthetic frame) | 30.1 MB | 16.6 MB |
| perf | CPU time per `act`, 200 calls | 18 ms | 12.6 ms |
| strace | system calls `openat` + `statx` + `read` in 50 `act`s | 853 | 102 |
| strace | system calls in 10 s of idling | 0 | 0 |

- `perf stat` had no hardware counters here; perf used the software clock.
- The `act` rows use a synthetic gradient, in which no two neighbouring pixels are equal. That is the worst
  case for the new encoder.
- What is left per `act`: half of the bytes are the answer itself, most of the allocations are the
  JSON message, the plugin's lines, and up to three helper threads for the picture. A computer with one core
  starts none.

What the profilers showed, and what was done:

| Finding | Change |
|---|---|
| 7100 of the allocations: scaling tables were made again for every picture | kept until the size changes |
| 1400 allocations: the whole tool list was built to check one name | list of names |
| The picture was copied about four times on the way into the answer | written straight into the line |
| PNG was tried for pictures where it cannot win | estimated while encoding |
| Empty workspaces were encoded, then thrown away | checked first |
| The number of cores was read from files for every picture | read once |

## Recording a video

`hyprmate record`, 2560x1600 at 60 pictures per second, every picture new, with gaps between the windows.
CPU time in the same virtual machine, one run each, over 7.5 s for `hyprmate` and the whole 8 s video for both:

| | Before | Now |
|---|---|---|
| `hyprmate` alone | 4.3 s | 2.3 s |
| `hyprmate` and `ffmpeg` together | 19.6 s | 12.2 s |

The first run on a real computer showed that recording was the only thing that cost much: 7.4 s of CPU time in
9 s ([report](reports/hardware-radeon-780m-rx7600m.md), before this change). Three things made the difference:

- `hyprmate` hands `ffmpeg` pictures in the form video uses (4:2:0, `planar.rs`). That is one pass instead of
  three copies, 6 instead of 16 MB per picture through the pipe, and `ffmpeg` has nothing to convert.
- Transparent pixels, the gaps between windows, were mixed with the background for whole rows. Now only the few
  pixels around them are.
- If only the pointer moved, only the pixels under it change.

The colours are now marked as BT.709, as players expect for HD. Before, the file did not say.

## Idle

| | Before | Now |
|---|---|---|
| Threads: `mcp` started / with one agent | 1 / 3 | 1 / 3 |
| Memory (RSS) after the start | 4.3 MB | 3.6 to 4.0 MB |
| Memory with one agent, after 100 pictures (14.7 MB of it synthetic frame) | 35.7 MB | 21.6 MB |
| Wakeups of `mcp` in 8 s, workspace unchanged (VM) | 0 | 0 |
| Wakeups of `view` in 10 s, nothing changes (VM) | 24 | 8 |

The 8 wakeups of `view` are Hyprland asking every window every 1.5 s whether it is alive; each must answer.
The viewer has no timer of its own any more. No thread polls while the plugin is connected; without the
plugin the viewer looks four times per second.

If a workspace keeps changing and nobody looks, the plugin reports up to 125 changes per second. After 100
unseen ones the driver now turns these reports off, and on again before the next picture. The order of the
commands was checked with the real plugin in the VM (with a limit of 3). The saving at full rate was not
measured there: the VM draws too slowly.

## Start and size

| | Before | Now |
|---|---|---|
| Binary, stripped | 5.77 MB | 1.82 MB |
| Crates in `Cargo.lock`, itself included | 51 | 44 |
| `hyprmate version`, whole process | 1.1 to 1.2 ms | 1.1 to 1.2 ms |
| First answer of `mcp` | 1.1 to 1.8 ms | 1.1 to 1.5 ms |

Build settings, one core, full desktop at 1280x720 / 2560x1440:

| Setting | Binary | Time |
|---|---|---|
| **thin LTO, default units (used)** | 1.82 MB | 4.4 / 12.2 ms |
| thin LTO, 1 unit | 1.70 MB | 5.1 / 13.9 ms |
| fat LTO, 1 unit | 1.62 MB | 5.7 / 14.9 ms |
| the same, `panic = "abort"` | 1.44 MB | 5.6 / 14.9 ms |
| the same as fat LTO, `opt-level = "s"` | 1.31 MB | 10.9 / 47.9 ms |

The smaller ones are slower. `panic = "abort"` would also let one bug end the work of all agents.

## Small computers

The code needs no vector instructions; on x86-64 it uses AVX2 if there is some. For ARMv6 (Pi Zero W):

- `cargo check --target arm-unknown-linux-gnueabihf` passes.
- **Emulated** (`qemu-arm`, CPU `arm1176`, musl): the 26 unit tests that existed then pass and `mcp` answers a short session.
- Speed on a real one is unknown. Whether Hyprland itself runs there was not looked at.

## Tests

`cargo test`: 55 tests. 81 % of the lines were run by the 47 that existed when that was measured
(`cargo llvm-cov`). Not covered are `view.rs` (0 %) and most of `capture/wayland.rs` (29 %), which need a
compositor; they were tried by hand in the VM with the real plugin.

Randomised tests, the same in every run, no fuzzer needed: line protocol (20 000 texts), coordinates
(20 000), arguments of actions (50 000), pictures of odd sizes (400), damaged MCP messages (3000 to the real
program). There are no `cargo-fuzz` targets.

They and the repetition found:

- `annotate` with huge numbers sent `inf` to the plugin. It is refused now.
- If the plugin went away just before a command, the driver could take the dead connection for a live one
  and return an old picture as "unchanged".

## MCP

Checked against the revision 2026-07-28, which has no `initialize`, and the four before it, which do. Both
kinds work, each with its own answers (`server/discover`, `resultType`, unsupported versions, `ping`).
Known deviation: a batch, which only 2025-03-26 has, is answered message by message and not as one list.
No MCP client other than the tests was used.

## Do it again

```sh
cd driver
cargo build --release --features synthetic --bins --examples
target/release/examples/bench picture.png
target/release/examples/load 100 10 target/release/hyprmate mcp
target/release/examples/load 50 10 strace -f -c target/release/hyprmate mcp
target/release/examples/load 10 0 valgrind --tool=dhat target/release/hyprmate mcp
```

For function names in the profiles build with `CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_DEBUG=1`.
