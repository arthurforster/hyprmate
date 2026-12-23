#!/usr/bin/env python3
"""Tiny client for the hyprpointer socket.  hp.py [-n NAME] 'cmd key=value' 'cmd ...'
Values may contain spaces when written as key='...'. Prints replies with timing."""
import os, re, socket, sys, time
from urllib.parse import quote, unquote

class Agent:
    def __init__(self, name="test", hello=True):
        base = f"{os.environ.get('XDG_RUNTIME_DIR', '/run/user/0')}/hypr"
        sig = os.environ.get("HYPRLAND_INSTANCE_SIGNATURE") or sorted(os.listdir(base))[-1]
        self.s = socket.socket(socket.AF_UNIX)
        self.s.connect(f"{base}/{sig}/.hyprpointer.sock")
        self.f = self.s.makefile("r")
        self.id, self.events = 0, []
        if hello:
            self("hello", name=name)

    def send(self, _command, **kw):
        self.id += 1
        self.s.sendall((" ".join([str(self.id), _command] + [f"{k}={quote(str(v), safe='-_.~/:,')}" for k, v in kw.items()]) + "\n").encode())
        return self.id

    def wait(self, want):
        rows = []
        for line in self.f:
            p = line.split()
            kv = {k: unquote(v) for k, v in (x.split("=", 1) for x in p[2:] if "=" in x)}
            if p[0] == "*":
                self.events.append((p[1], kv))
            elif int(p[0]) == want:
                if p[1] == "+":
                    rows.append(kv)
                else:
                    return p[1] == "ok", kv, rows
        raise EOFError("connection closed")

    def __call__(self, _command, **kw):
        ok, kv, rows = self.wait(self.send(_command, **kw))
        if not ok:
            raise RuntimeError(f"{_command}: {kv}")
        return (kv, rows) if rows else kv

def parse(s):
    cmd, _, rest = s.partition(" ")
    return cmd, {k: (a or b).encode().decode("unicode_escape").encode("latin1").decode() if "\\" in (a or b) else (a or b) for k, a, b in re.findall(r"(\w+)=(?:'([^']*)'|(\S*))", rest)}

if __name__ == "__main__":
    args = sys.argv[1:]
    name = "test"
    if args[:1] == ["-n"]:
        name, args = args[1], args[2:]
    a = Agent(name)
    for s in args:
        if s.startswith("sleep "):
            time.sleep(float(s[6:]))
            continue
        c, kw = parse(s)
        t = time.time()
        try:
            r = a(c, **kw)
        except RuntimeError as e:
            r = f"ERR {e}"
        print(f"{(time.time() - t) * 1000:7.0f}ms {s[:60]:60} {r}")
