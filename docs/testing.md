# Testing

## Without Hyprland

```sh
cargo test --manifest-path driver/Cargo.toml
```

tests the driver against a stand-in for the plugin. It needs no desktop and touches nothing, only the
programs `dbus-daemon` and `busctl` (Arch: `dbus`, `systemd`).

## End to end

`tests/run.py` tests plugin and Hyprland together. A simulated human (a virtual mouse and keyboard) works
at the same time as one or more agents, in terminals, GTK, Chromium and X11 programs.

**Never run it in a session you are using.** It moves the real pointer, types into whatever has the focus,
and after each test it ends every program that has a window in the session.

Do not use a nested Hyprland either: the simulated mouse and keyboard are devices of the whole computer
(`/dev/uinput`), so they would act on the outer session, which is yours.

Suitable are:

- **a virtual machine** with a Hyprland session and one monitor. A crash then harms nothing, and a snapshot
  makes the start repeatable. If the graphics are rendered by the processor, set `SLOW=3` or higher.
- **a second login on your computer**, for tests on a real graphics card. [hardware.md](hardware.md) does that
  with a script. The tests only reach the session on the visible console, so do not change back while they run.

### Steps

Inside that session, as its user:

```sh
sudo pacman -S --needed python python-gobject gdk-pixbuf2 gtk4 foot wl-clipboard chromium firefox featherpad qt6-wayland hyprlock xterm xorg-xwayland ffmpeg waybar
sudo modprobe uinput
sudo setfacl -m "u:$USER:rw" /dev/uinput          # until the next restart

make -C plugin
cargo build --release --locked --manifest-path driver/Cargo.toml
hyprctl plugin load "$PWD/plugin/build/hyprmate.so"
hyprctl hyprmate status                            # answers: hyprmate <version> (running)

export HYPRMATE_PLUGIN="$PWD/plugin/build/hyprmate.so"   # for the test that unloads and loads it
export HYPRMATE="$PWD/driver/target/release/hyprmate"     # for the tests of the whole chain, else they are skipped
python tests/run.py                               # all tests
python tests/run.py toolkit chromium              # only these
```

Start with an empty workspace 1 on the screen and an English (US) keyboard layout for the simulated human.
Each test prints `ok` or `FAIL` with the reason; the exit code is 0 if all have passed. The test with random
input repeats itself with the same `SEED` (default 1).

To try a new build, `hyprctl plugin unload` the old file first. Copy the new one to another file name, as
the loader may keep the old code under the same name.

### By hand

`tests/client.py` sends single commands of the [protocol](protocol.md) and shows the answers with their
duration:

```sh
python tests/client.py 'claim ws=2' 'spawn cmd=foot' 'sleep 1' windows "type text='hello'"
```
