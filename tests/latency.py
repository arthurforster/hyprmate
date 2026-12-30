#!/usr/bin/env python3
"""Measures the running plugin and driver on a hidden workspace: python latency.py [ROUNDS]

Needs HYPRMATE (path of the program) for the part about pictures. Opens and closes windows of its own only.
"""

import os
import statistics
import subprocess
import sys
import tempfile
import time

from client import Agent
from run import Mcp, hyprmate


def show(name, times):
    times.sort()
    print(f"  {name:28} median {statistics.median(times):7.2f} ms   95 % below {times[int(len(times) * 0.95)]:7.2f} ms", flush=True)


def timed(times, call):
    start = time.perf_counter()
    result = call()
    times.append((time.perf_counter() - start) * 1000)
    return result


def commands(rounds):
    print("commands to the plugin")
    a = Agent("latency", timeout=120)
    a.do("claim", ws=2)
    a.do("spawn", cmd="foot -a robot sh -c 'exec cat > /dev/null'")
    while not a.do("windows"):
        time.sleep(0.1)
    time.sleep(1)
    script = {
        "info": {},
        "windows": {},
        "move": {"x": 200, "y": 200},
        "click": {"x": 300, "y": 300},
        "type": {"text": "hello wörld 你 1\n"},
        "key": {"keys": "ctrl+a Return"},
        "scroll": {"x": 300, "y": 300, "dy": 3},
    }
    times = {name: [] for name in script}
    for _ in range(rounds):
        for name, args in script.items():
            timed(times[name], lambda name=name, args=args: a.do(name, **args))
    for name, values in times.items():
        show(name, values)
    a.do("close", win=a.do("windows")[0]["addr"])
    a.close()


def cpu_seconds(pid):
    with open(f"/proc/{pid}/stat") as f:
        fields = f.read().rpartition(")")[2].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def pictures(rounds):
    print("the whole chain, from the MCP call to the picture in the answer")
    m = Mcp(hyprmate())
    m.tool("attach", workspace="2")
    m.tool("launch", command="foot -a robot sh -c 'exec cat'", wait_ms=20000)
    typing, looking = [], []
    for i in range(rounds):
        timed(typing, lambda i=i: m.tool("act", actions=[{"action": "type", "text": f"{i} "}]))
        timed(looking, lambda: m.tool("look"))
    show("act: type, with picture", typing)
    show("look: nothing new", looking)
    hyprland = subprocess.check_output(["pidof", "Hyprland"], text=True).split()[0]
    before = cpu_seconds(hyprland), cpu_seconds(m.proc.pid)
    time.sleep(10)
    after = cpu_seconds(hyprland), cpu_seconds(m.proc.pid)
    print(f"  10 s without work: Hyprland {after[0] - before[0]:.2f} s CPU, hyprmate {after[1] - before[1]:.2f} s CPU")
    m.close()


def video():
    print("video of a workspace that changes all the time, 60 fps for 10 s")
    a = Agent("latency")
    a.do("claim", ws=2)
    a.do("spawn", cmd="foot -a robot sh -c 'while :; do date +%N; sleep 0.005; done'")
    time.sleep(2)
    hyprland = subprocess.check_output(["pidof", "Hyprland"], text=True).split()[0]
    before = cpu_seconds(hyprland)
    with tempfile.TemporaryDirectory() as folder:
        command = [hyprmate(), "record", "2", "-o", f"{folder}/video.mp4", "--fps", "60", "--seconds", "10"]
        record = subprocess.Popen(command, stderr=subprocess.PIPE, text=True)
        time.sleep(9)
        print(f"  after 9 s: hyprmate {cpu_seconds(record.pid):.2f} s CPU, Hyprland {cpu_seconds(hyprland) - before:.2f} s CPU")
        print("  " + record.communicate()[1].strip().splitlines()[-1])
    for w in a.do("windows"):
        a.do("close", win=w["addr"])
    a.close()


def main():
    rounds = int(sys.argv[1]) if sys.argv[1:] else 100
    commands(rounds)
    pictures(rounds)
    video()


if __name__ == "__main__":
    main()
