#!/bin/bash
# Tests and measures Hyprmate on a real computer, in a session of its own. See docs/hardware.md.
set -euo pipefail

dir=/var/tmp/hyprmate-test
user=hyprmate-test
report=$dir/report

# As yourself, in your normal session: builds everything and puts it where the test user can read it.
prepare() {
  cd "$(dirname "$(readlink -f "$0")")/.."
  make -C plugin
  cargo build --release --locked --manifest-path driver/Cargo.toml
  mkdir -p "$dir"
  install -m 755 plugin/build/hyprmate.so driver/target/release/hyprmate tests/hardware.sh "$dir/"
  install -m 644 tests/*.{py,lua,html,conf} "$dir/"
  git rev-parse HEAD >"$dir/commit"
  chmod 755 "$dir"
  echo "Ready. Next: sudo $dir/hardware.sh setup"
}

# As root: the test user, and its access to simulated input devices until the next restart.
setup() {
  id "$user" &>/dev/null || useradd --create-home "$user"
  install -d -o "$user" "$report"
  modprobe uinput
  setfacl -m "u:$user:rw" /dev/uinput
  echo "Set a password for the login on the other console:"
  passwd "$user"
  echo "Next: save your work, press Ctrl+Alt+F3, log in as $user and enter: $dir/hardware.sh start"
}

# As the test user, on another console. With names of tests it runs only these.
start() {
  [[ $(id -un) == "$user" ]] || { echo "Only for the user $user, never in your own session." >&2; exit 1; }
  rm -rf "${report:?}"/*
  export HYPRMATE_TESTS="$*"
  local began
  began=$(date +%s)
  # Not with start-hyprland: it would start another session after a crash.
  Hyprland --config "$dir/hardware.lua" &>"$report/hyprland-output.txt" || true
  find ~/.cache/hyprland -name 'hyprlandCrashReport*.txt' -newermt "@$began" -exec cp {} "$report/" \; 2>/dev/null || true
  chmod -R a+rX "$report"
  [[ ! -s $report/console.txt ]] || echo "INVALID: another console was in front for a while. Please start again and stay here."
  echo "Done. Log out with 'exit' and go back with Ctrl+Alt+F1 or F2. The report is in $report"
}

# Nothing that identifies the computer: no serial numbers, no host name.
system() {
  echo "hyprmate $(cat "$dir/commit")"
  hyprctl version | head -1
  echo "kernel $(uname -r)"
  grep -m1 "model name" /proc/cpuinfo | sed 's/.*: //'
  lspci -k | grep -EA3 "VGA|3D|Display" | grep -E "VGA|3D|Display|driver in use"
  pacman -Q mesa nvidia-utils 2>/dev/null || true
  hyprctl -j monitors all | python3 -c 'import json, sys
for m in json.load(sys.stdin): print(*(f"{k}={m[k]}" for k in ("name", "width", "height", "refreshRate", "scale", "transform", "vrr", "currentFormat")))'
}

one_monitor() {
  hyprctl -j monitors | python3 -c 'import json, sys
for m in json.load(sys.stdin)[1:]: print(m["name"])' | while read -r name; do
    hyprctl eval "hl.monitor({ output = \"$name\", disabled = true })"
  done
}

# On a console in the background Hyprland draws nothing and the simulated devices stop working.
watch_console() {
  local own now
  own=$(cat /sys/class/tty/tty0/active)
  while sleep 1; do
    now=$(cat /sys/class/tty/tty0/active)
    [[ $now == "$own" ]] || echo "$(date +%T) INVALID: $now was in front instead of $own"
  done
}

# Started by the session itself.
inside() {
  local tests watcher
  exec </dev/null # a program that reads from the console in the background is stopped
  read -ra tests <<<"${HYPRMATE_TESTS-}"
  export HYPRMATE=$dir/hyprmate HYPRMATE_PLUGIN=$dir/hyprmate.so HYPRMATE_TEST_LOGS=$report PYTHONDONTWRITEBYTECODE=1
  cd "$dir"
  watch_console &>"$report/console.txt" &
  watcher=$!
  sleep 3
  system &>"$report/system.txt" || true
  {
    hyprctl plugin load "$HYPRMATE_PLUGIN"
    "$HYPRMATE" doctor
  } &>"$report/doctor.txt" || true
  one_monitor &>/dev/null || true
  timeout 300 python3 latency.py &>"$report/latency.txt" || echo "exit code $?" >>"$report/latency.txt"
  timeout 1500 python3 run.py "${tests[@]}" &>"$report/tests.txt" || echo "exit code $?" >>"$report/tests.txt"
  kill "$watcher"
  hyprctl dispatch 'hl.dsp.exit()'
}

# As root: removes everything again.
cleanup() {
  if id "$user" &>/dev/null; then
    setfacl -x "u:$user" /dev/uinput # as long as the name exists
    loginctl terminate-user "$user" 2>/dev/null || true
    for signal in TERM KILL; do
      pkill "-$signal" -u "$user" || break
      sleep 2
    done
    userdel --remove "$user"
  fi
  rm -rf "$dir"
  echo "Removed: the user $user, its files and $dir"
}

case ${1-} in
  prepare | setup | start | inside | cleanup) "$@" ;;
  *) echo "usage: $0 prepare | setup | start [test ...] | cleanup   (see docs/hardware.md)" >&2; exit 2 ;;
esac
