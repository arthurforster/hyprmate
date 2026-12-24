# Testing on a real computer

Hyprmate was developed in a virtual machine without a graphics card. This runs all tests and measurements
on a real one and writes a report. It takes about 15 minutes, most of it without you.

The tests move the mouse, type, and close windows. They therefore run as a separate user, on another
console, where they reach neither your files nor your session. Save your work first all the same: a graphics
driver that crashes takes both sessions with it.

You need the same Hyprland version as in the [README](../README.md#requirements) and:

```sh
sudo pacman -S --needed base-devel git rust python python-gobject gdk-pixbuf2 gtk4 foot xterm xorg-xwayland \
  ffmpeg pciutils acl wl-clipboard chromium firefox featherpad qt6-wayland hyprlock waybar
```

Tests whose program is missing are skipped, so the last seven are optional.

## Steps

1. Build, as yourself:

   ```sh
   git clone https://github.com/arthurforster/Hyprmate.git hyprmate
   cd hyprmate
   tests/hardware.sh prepare
   ```

2. Create the user `hyprmate-test` and choose a password for it:

   ```sh
   sudo tests/hardware.sh setup
   ```

3. Press **Ctrl+Alt+F3**, log in as `hyprmate-test` and enter:

   ```sh
   /var/tmp/hyprmate-test/hardware.sh start
   ```

   Hands off mouse and keyboard until the text console is back, and **stay on this console**, even if nothing
   seems to happen for minutes. In the background Hyprland draws nothing and the simulated mouse and keyboard
   lose their rights: the run is then invalid, and the script says so.

   To repeat single tests, name them: `hardware.sh start viewer chromium`. The measurements run every time.

   If something hangs, **Ctrl+Alt+Q** ends the
   session. If that does not help either, Hyprland itself hangs and no key reaches it: run
   `sudo pkill -KILL -u hyprmate-test` over ssh, or restart the computer.

4. Enter `exit` and go back to your desktop with **Ctrl+Alt+F1** or **F2**. The report is in
   `/var/tmp/hyprmate-test/report`:

   | File | Content |
   |---|---|
   | `system.txt` | versions, processor, graphics card, monitors; no serial numbers, no host name |
   | `doctor.txt` | whether the plugin loads |
   | `latency.txt` | duration of commands and pictures, CPU time |
   | `tests.txt` | result of every test |
   | `<test>.log` | for a test that failed: windows, focus and Hyprland's log from that time |
   | `console.txt` | must be empty; else another console was in front and the run does not count |
   | `hyprland-output.txt`, `hyprlandCrashReport*.txt` | only interesting if something went wrong |

5. Remove the user and the files again when you no longer need them:

   ```sh
   sudo tests/hardware.sh cleanup
   ```

## With Claude Code

A Claude Code on the same computer can do everything except the steps 2 and 3. Start it in the cloned
folder and tell it:

> Read docs/hardware.md. Do step 1, then tell me when it is my turn for the steps 2 and 3. After that read
> the report. For every test that failed, find out why, without running the tests in this session. Write
> docs/reports/hardware-<graphics card>.md with system, measurements and results. Before you commit it,
> check that it contains nothing personal.

To try the real thing afterwards, install Hyprmate as described in the README, connect it, and give Claude
Code a small task on another workspace while you keep working.
