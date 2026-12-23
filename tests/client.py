#!/usr/bin/env python3
"""Minimal client for the plugin socket (docs/protocol.md), also usable by hand:

client.py [-n NAME] 'claim ws=2' "type text='hello world'" 'sleep 1' windows
"""

import os
import re
import socket
import sys
import time
from urllib.parse import quote, unquote

TIMEOUT = 30 * max(1, float(os.environ.get("SLOW", "1")) / 2)


class AgentError(RuntimeError):
    def __init__(self, command, reply):
        super().__init__(f"{command}: {reply.get('code')}: {reply.get('msg')}")
        self.code = reply.get("code")


def socket_path():
    base = f"{os.environ.get('XDG_RUNTIME_DIR', f'/run/user/{os.getuid()}')}/hypr"
    signature = os.environ.get("HYPRLAND_INSTANCE_SIGNATURE") or max(os.listdir(base), key=lambda d: os.stat(f"{base}/{d}").st_mtime)
    return f"{base}/{signature}/.hyprmate.sock"


class Agent:
    def __init__(self, name="test", hello=True, timeout=TIMEOUT):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(timeout)
        self.sock.connect(socket_path())
        self.file = self.sock.makefile("r")
        self.id, self.events, self.replies = 0, [], {}
        if hello:
            self.do("hello", name=name)

    def send(self, command, **args):
        self.id += 1
        words = [str(self.id), command] + [f"{k}={quote(str(v), safe='-_.~/:,')}" for k, v in args.items()]
        self.sock.sendall((" ".join(words) + "\n").encode())
        return self.id

    def wait(self, want):
        rows = []
        while want not in self.replies:
            line = self.file.readline()
            if not line:
                raise EOFError("connection closed")
            head, kind, *rest = line.split()
            values = {k: unquote(v) for k, v in (x.split("=", 1) for x in rest if "=" in x)}
            if head == "*":
                self.events.append((kind, values))
            elif kind == "+":
                rows.append(values)
            else:
                self.replies[int(head)] = (kind == "ok", values, rows)
                rows = []
        return self.replies.pop(want)

    def do(self, command, **args):
        ok, values, rows = self.wait(self.send(command, **args))
        if not ok:
            raise AgentError(command, values)
        return rows if command in ("windows", "status") else values

    def close(self):
        self.file.close()
        self.sock.close()


def main():
    args, name = sys.argv[1:], "cli"
    if args[:1] == ["-n"]:
        name, args = args[1], args[2:]
    agent = Agent(name)
    for arg in args:
        command, _, rest = arg.partition(" ")
        if command == "sleep":
            time.sleep(float(rest))
            continue
        values = {k: a or b for k, a, b in re.findall(r"(\w+)=(?:'([^']*)'|(\S*))", rest)}
        start = time.time()
        try:
            result = agent.do(command, **values)
        except AgentError as e:
            result = f"error: {e}"
        print(f"{(time.time() - start) * 1000:6.0f} ms  {arg[:60]:60}  {result}")


if __name__ == "__main__":
    main()
