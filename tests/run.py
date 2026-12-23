#!/usr/bin/env python3
"""End-to-end tests. Run inside a throw-away Hyprland session with the plugin loaded: they open
windows, type, and create a virtual keyboard and mouse. See docs/testing.md.

    tests/run.py [name ...]
"""

import json
import os
import random
import subprocess
import sys
import tempfile
import time
import traceback
import unittest

from client import Agent, AgentError
from human import Human

SLOW = float(os.environ.get("SLOW", "1"))  # raise on emulated hardware
HERE = os.path.dirname(os.path.abspath(__file__))
SEED = int(os.environ.get("SEED", "1"))
TESTS = []


def test(f):
    TESTS.append(f)
    return f


def ctl(*args):
    for _ in range(5):
        r = subprocess.run(["hyprctl", *args], capture_output=True, text=True, check=False)
        if "didn't respond" not in r.stdout + r.stderr:
            break
    return r.stdout


def query(what):
    return json.loads(ctl("-j", what))


def until(condition, what, timeout=6):
    end = time.time() + timeout * SLOW
    while time.time() < end:
        if value := condition():
            return value
        time.sleep(0.1)
    raise AssertionError(f"timeout: {what}")


def plugin(action, path):
    """Loads or unloads the plugin. hyprctl gives up after 5 s, so look at the result, not at its answer."""

    def done():
        if ("offhand" in ctl("plugin", "list")) == (action == "load"):
            return True
        ctl("plugin", action, path)
        return False

    until(done, f"plugin {action}", 10)


def equal(a, b, what=""):
    assert a == b, f"{what}: {a!r} != {b!r}"


class Session:
    """Windows and files of one test."""

    def __init__(self, human):
        self.human, self.dir, self.agents, self.procs = human, tempfile.mkdtemp(prefix="offhand-"), [], []

    def file(self, name):
        try:
            with open(f"{self.dir}/{name}", encoding="utf-8", errors="replace") as f:
                return f.read()
        except FileNotFoundError:
            return ""

    def expect(self, name, text):
        try:
            until(lambda: self.file(name) == text, name)
        except AssertionError:
            raise AssertionError(f"{name}: wanted {text!r}, got {self.file(name)!r}") from None

    def agent(self, name, ws):
        a = Agent(name)
        self.agents.append(a)
        a.do("claim", ws=ws)
        return a

    def run(self, *cmd):
        self.procs.append(subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True))

    def cat(self, name):
        """A terminal that writes what is typed to a file."""
        return f"sh -c 'stty -echoctl; exec cat > {self.dir}/{name}'"

    def human_window(self, *cmd, cls):
        self.run(*cmd)
        until(lambda: any(c["class"] == cls for c in query("clients")), f"window {cls}")
        until(lambda: query("activewindow").get("class") == cls, f"focus on {cls}")

    def close(self):
        for a in self.agents:
            a.close()
        for c in query("clients"):
            subprocess.run(["kill", str(c["pid"])], stderr=subprocess.DEVNULL, check=False)
        for p in self.procs:
            p.terminate()
        until(lambda: not query("clients"), "windows closed")


class GtkApp:
    """The test application (app.py) and what it reported."""

    def __init__(self, s, name="gtk"):
        self.s, self.name = s, name

    def command(self, app_id, windows=1):
        return f"python3 {HERE}/app.py {self.s.dir}/{self.name} {app_id} {windows}"

    def log(self, event=None, window=None):
        lines = [json.loads(x) for x in self.s.file(self.name).splitlines() if x.endswith("}")]
        return [x for x in lines if event in (None, x["event"]) and window in (None, x["window"])]

    def point(self, agent, win, widget, window=1):
        def settled():
            w = next(w for w in agent.do("windows") if w["addr"] == win["addr"])
            log = self.log("layout", window)
            return log and abs(log[-1]["area"][2] - float(w["w"])) < 40 and (w, log[-1][widget])

        w, layout = until(settled, "layout", 15)
        return {"x": float(w["x"]) + layout[0], "y": float(w["y"]) + layout[1]}


def window(agent, cls, timeout=8):
    return until(lambda: next((w for w in agent.do("windows") if cls in w["class"]), None), f"window {cls} for the agent", timeout)


@test
def hidden_workspace(s):
    """The agent works on an invisible workspace; focus, workspace and pointer of the human stay."""
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    s.human.move(0.4, 0.4)
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    text = 'hello äöü ß € 你好 😀 {}[]\\~ "quoted"\n'
    s.human.type("human ")
    a.do("click", x=300, y=300)
    a.do("type", text=text)
    s.human.type("types")
    a.do("type", text="second line\n")
    s.human.type(" on\n")
    s.expect("agent", text + "second line\n")
    s.expect("human", "human types on\n")
    equal(query("activeworkspace")["id"], 1, "workspace")
    equal(query("activewindow")["class"], "human", "focus")
    pos = query("cursorpos")
    m = query("monitors")[0]
    assert abs(pos["x"] - m["width"] / m["scale"] * 0.4) < 3, pos


@test
def same_application(s):
    """Both use windows of one process: they share one wl_keyboard and one wl_pointer."""
    s.run("foot", "--server")
    time.sleep(1.5 * SLOW)
    s.human_window("footclient", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    s.human.move(0.5, 0.5)
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"footclient -a robot {s.cat('agent')}")
    window(a, "robot")
    human, agent = "", ""
    for i in range(3):
        a.do("click", x=300, y=300)
        s.human.type(f"human {i}\n")
        line = f"agent {i} äöü {{}}\n"
        a.do("type", text=line)
        s.human.move(0.5 + i / 50, 0.5)
        human, agent = human + f"human {i}\n", agent + line
    s.human.type("end\n")
    s.expect("agent", agent)
    s.expect("human", human + "end\n")
    equal(query("activewindow")["class"], "human", "focus")


@test
def many_characters(s):
    """Far more different characters than the keymap has spare keys."""
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    text = "".join(chr(c) for c in (*range(0x410, 0x450), *range(0x3B1, 0x3CA), *range(0x4E00, 0x4E28))) + "\n"
    a.do("type", text=text)
    a.do("type", text="abc ä\n")
    s.expect("agent", text + "abc ä\n")


@test
def toolkit(s):
    """GTK 4 on an invisible workspace: buttons, text, slider, menus, scrolling, modifiers."""
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    app = GtkApp(s)
    a = s.agent("one", 2)
    a.do("spawn", cmd=app.command("test.robot"))
    w = window(a, "test.robot", 15)
    p = app.point(a, w, "button")
    a.do("click", **p)
    until(lambda: len(app.log("clicked")) == 1, "one click")

    a.do("click", **app.point(a, w, "entry"))
    a.do("type", text="Größe 5 €")
    until(lambda: app.log("text") and app.log("text")[-1]["text"] == "Größe 5 €", "entry text")
    a.do("key", keys="ctrl+a BackSpace")
    until(lambda: app.log("text")[-1]["text"] == "", "entry cleared with ctrl+a")

    p = app.point(a, w, "area")
    a.do("click", **p, count=2)
    until(lambda: [x["count"] for x in app.log("press")] == [1, 2], "double click")
    a.do("click", **p, button="right", mods="ctrl")
    until(lambda: app.log("press")[-1]["button"] == 3 and app.log("press")[-1]["ctrl"], "ctrl + right click")
    a.do("scroll", **p, dy=3)
    until(lambda: round(sum(x["dy"] for x in app.log("scroll"))) == 3, "scroll down")

    p = app.point(a, w, "scale")
    width = app.log("layout")[-1]["scale"][2]
    a.do("drag", path=f"{p['x'] - width * 0.4:.0f},{p['y']}:{p['x'] + width * 0.3:.0f},{p['y']}")
    until(lambda: app.log("scale") and 70 < app.log("scale")[-1]["value"] < 90, "slider dragged")

    # menu with the keyboard, then with the mouse
    p = app.point(a, w, "menu")
    a.do("click", **p)
    time.sleep(0.5 * SLOW)
    s.human.type("human")  # an open menu of the agent must not swallow the human's keys
    a.do("key", keys="Down Down Return")
    until(lambda: app.log("menu"), "menu item chosen with the keyboard")
    a.do("click", **p)
    time.sleep(0.5 * SLOW)
    a.do("click", x=p["x"], y=p["y"] + 60)
    until(lambda: len(app.log("menu")) == 2, "menu item chosen with the mouse")
    s.human.type(" ok\n")
    s.expect("human", "human ok\n")
    equal(query("activewindow")["class"], "human", "focus")


@test
def shared_pointer(s):
    """Two windows of one GTK process, the human's mouse is inside one of them."""
    app = GtkApp(s)
    a = s.agent("one", 2)
    s.human_window("sh", "-c", "exec " + app.command("test.shared", 2), cls="test.shared")
    until(lambda: len({x["window"] for x in app.log("layout")}) == 2, "layout", 15)
    second = next(c for c in query("clients") if c["title"] == "window 2")
    ctl("eval", f'hl.dispatch(hl.dsp.window.move({{ workspace = "2", follow = false, window = "address:{second["address"]}" }}))')
    w = window(a, "test.shared")
    until(lambda: query("activewindow").get("title") == "window 1", "human in window 1")
    m = query("monitors")[0]
    first = next(c for c in query("clients") if c["title"] == "window 1")
    centre = [(first["at"][i] + first["size"][i] * k) / m[side] for i, side, k in ((0, "width", 0.5), (1, "height", 0.75))]
    time.sleep(0.6 * SLOW)  # new layout after the resize
    p = {"x": float(w["x"]) + float(w["w"]) / 2, "y": float(w["y"]) + float(w["h"]) * 0.75}
    for i in range(3):
        s.human.move(centre[0] + i / 100, centre[1])
        a.do("click", **p)
        s.human.click(centre[0], centre[1] - i / 100)
    until(lambda: len(app.log("press", 1)) == 3 and len(app.log("press", 2)) == 3, "three clicks in each window")
    equal(len(app.log("release", 1)), 3, "releases of the human")
    equal(len(app.log("release", 2)), 3, "releases of the agent")


@test
def chromium(s):
    """A browser on an invisible workspace: text, a native drop-down, buttons, scrolling."""
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    a = s.agent("one", 2)
    a.do(
        "spawn",
        cmd=f"chromium --no-sandbox --test-type --no-first-run --ozone-platform=wayland --user-data-dir={s.dir}/profile --app=file://{HERE}/page.html",
    )

    def state():
        title = next((w["title"] for w in a.do("windows") if "state {" in w["title"]), None)
        return title and json.loads(title[title.index("{") : title.rindex("}") + 1])

    until(state, "page loaded", 30)
    w = a.do("windows")[0]

    def at(x, y):
        return {"x": float(w["x"]) + x, "y": float(w["y"]) + y}

    a.do("click", **at(100, 30))
    s.human.type("human ")
    a.do("type", text="Grüße 你好 {}")
    until(lambda: state()["text"] == "Grüße 你好 {}", "text field")
    a.do("click", **at(100, 150))
    until(lambda: state()["clicks"] == 1, "button")
    a.do("click", **at(100, 90))
    time.sleep(SLOW)
    s.human.type("types\n")  # the open drop-down must survive this
    a.do("key", keys="Down Down Return")
    until(lambda: state()["choice"] == "three", "drop-down")
    a.do("scroll", **at(500, 300), dy=5)
    until(lambda: state()["scrolled"], "scrolled")
    assert state()["trusted"], "untrusted events"
    s.expect("human", "human types\n")
    equal(query("activewindow")["class"], "human", "focus")


@test
def x11(s):
    """XWayland windows: own pointer always, keyboard while the human is not in an X11 window."""
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    a = s.agent("one", 2)
    a.do("spawn", cmd=f'xterm -class robot -u8 -e "{s.cat("agent")}"')
    window(a, "robot", 15)
    a.do("click", x=200, y=200)
    a.do("type", text="hello X11 äö\n")
    s.human.type("human\n")
    a.do("type", text="more\n")
    s.expect("agent", "hello X11 äö\nmore\n")
    s.expect("human", "human\n")
    equal(query("activewindow")["class"], "human", "focus")


@test
def fullscreen_human(s):
    """The human watches something in fullscreen; new windows of the agent must not disturb."""
    s.human_window("foot", "-F", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    until(lambda: query("activewindow")["fullscreen"], "fullscreen")
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    a.do("type", text="works\n")
    s.expect("agent", "works\n")
    now = query("activewindow")
    assert now["class"] == "human" and now["fullscreen"], now


@test
def human_first(s):
    """On the agent's own workspace the human has right of way."""
    a = s.agent("one", 1)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    s.human.click(0.5, 0.5)
    s.human.type("human")
    start = time.time()
    reply = a.do("type", text=" agent\n")
    assert reply.get("user") == "1" and time.time() - start > 0.3, reply
    s.expect("agent", "human agent\n")


@test
def disconnect(s):
    """A driver that dies must not leave keys, focus or claims behind."""
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    a.do("down", x=300, y=300)
    a.send("type", text="y" * 30000)
    a.close()
    s.agents.clear()
    b = until(lambda: s.agent("two", 2), "claim after a crash")
    b.do("key", keys="ctrl+u")
    b.do("type", text="\nfine\n")
    until(lambda: s.file("agent").endswith("fine\n"), "typing after a crash")


@test
def two_agents(s):
    a, b = s.agent("one", 2), s.agent("two", 3)
    for agent, name in ((a, "a"), (b, "b")):
        agent.do("spawn", cmd=f"foot -a robot{name} {s.cat(name)}")
    window(a, "robota"), window(b, "robotb")
    ids = []
    for i in range(10):
        ids += [(a, a.send("type", text=f"a{i} ä\n")), (b, b.send("type", text=f"b{i} ö\n"))]
    assert all(agent.wait(i)[0] for agent, i in ids)
    s.expect("a", "".join(f"a{i} ä\n" for i in range(10)))
    s.expect("b", "".join(f"b{i} ö\n" for i in range(10)))
    try:
        s.agent("three", 2)
        raise AssertionError("a workspace was claimed twice")
    except AgentError as e:
        equal(e.code, "claimed")


@test
def stop_and_resume(s):
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    pending = a.send("type", text="x" * 20000)
    ctl("offhand", "stop")
    ok, reply, _ = a.wait(pending)
    assert not ok and reply["code"] == "stopped", reply
    try:
        a.do("type", text="no")
        raise AssertionError("typed while stopped")
    except AgentError as e:
        equal(e.code, "stopped")
    ctl("offhand", "resume")
    a.do("key", keys="Return")


@test
def errors(s):
    a = Agent("one")
    s.agents.append(a)
    for command, args, code in (
        ("click", {"x": 1, "y": 1}, "noclaim"),
        ("claim", {"ws": "2"}, None),
        ("click", {"x": 99999, "y": 1}, "outside"),
        ("click", {"x": 100, "y": 100}, "nowindow"),
        ("click", {"x": "nan", "y": 1}, "proto"),
        ("key", {"keys": "ctrl+nonsense"}, "nokey"),
        ("type", {"text": "x"}, "nowindow"),
        ("focus", {"win": "0x1"}, "nowindow"),
        ("fly", {}, "proto"),
    ):
        try:
            a.do(command, **args)
            equal(None, code, command)
        except AgentError as e:
            equal(e.code, code, command)


@test
def garbage(s):
    """Random input on the socket: errors are fine, a dead compositor is not."""
    rng = random.Random(SEED)
    numbers = ["0", "-1", "1e308", "-1e308", "nan", "inf", "99999999999999999999", "0.5", "", "x", "%", "%zz", "%00", "300"]
    commands = [
        "hello",
        "claim",
        "release",
        "info",
        "windows",
        "move",
        "click",
        "down",
        "up",
        "drag",
        "scroll",
        "type",
        "key",
        "focus",
        "close",
        "settle",
        "mark",
        "subscribe",
        "status",
        "watch",
        "cancel",
        "",
        "\0",
        "ä",
    ]
    keys = [
        "ws",
        "x",
        "y",
        "dx",
        "dy",
        "w",
        "h",
        "button",
        "count",
        "mods",
        "path",
        "ms",
        "text",
        "keys",
        "hold",
        "win",
        "quiet",
        "min",
        "timeout",
        "shape",
        "events",
        "name",
        "color",
        "proto",
        "monitor",
        "",
    ]
    values = [
        *numbers,
        "2",
        "name:a",
        "special:x",
        "left",
        "ctrl",
        "ctrl+",
        "++",
        "Return",
        "0,0:9,9",
        "1,2:nan,3:",
        "box",
        "dirty,cursor",
        "a" * 5000,
        "%F0%9F%98%80",
        "%ff%fe",
        "\u202e",
        "ff7a59",
    ]
    answered = 0
    s.agent("bystander", 3).do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    for _ in range(12):
        a = Agent("fuzz", hello=rng.random() < 0.8)
        s.agents.append(a)
        if rng.random() < 0.8:
            a.send("claim", ws=2)
        for i in range(150):
            words = [str(rng.choice([i, -1, "", "x"])), rng.choice(commands)]
            words += [f"{rng.choice(keys)}={rng.choice(values)}" for _ in range(rng.randrange(6))]
            line = " ".join(words).encode() if rng.random() < 0.9 else rng.randbytes(rng.randrange(80))
            try:
                a.sock.sendall(line + b"\n")
            except OSError:
                break
        if rng.random() < 0.3:
            a.close()  # in the middle of it
            continue
        a.send("release")
        end = f"{a.send('status')} ok"
        replies = [a.file.readline()]
        while replies[-1] and not replies[-1].startswith(end):
            replies.append(a.file.readline())
        assert replies[-1], "the plugin hung up"
        answered += sum(" err " in r or " ok" in r for r in replies)
    assert answered > 500, f"only {answered} answers"
    big = Agent("big", hello=False)
    s.agents.append(big)
    try:
        for _ in range(100):
            big.sock.sendall(b"x" * 100_000)  # a line that never ends
        raise AssertionError("an endless line was accepted")
    except OSError:
        pass
    until(lambda: "running" in ctl("offhand", "status"), "Hyprland answers", 10)
    for a in s.agents[1:]:
        a.close()
    b = until(lambda: s.agent("after", 2), "a new agent")
    b.do("info")


@test
def never_reads(s):
    """A client that does not read its replies must not fill the compositor's memory."""
    pid = subprocess.run(["pidof", "Hyprland"], capture_output=True, text=True, check=True).stdout.split()[0]

    def memory():
        with open(f"/proc/{pid}/statm", encoding="ascii") as f:
            return int(f.read().split()[1]) * 4096 // 1_000_000

    before = memory()
    a = Agent("deaf", timeout=5)
    s.agents.append(a)
    try:
        for _ in range(400):
            a.sock.sendall(b"1 status\n" * 1000)
    except OSError:
        pass
    until(lambda: "running" in ctl("offhand", "status"), "Hyprland answers", 20)
    assert memory() - before < 30, f"{memory() - before} MB more"


@test
def reload_plugin(s):
    """Unloading while agents are at work; needs OFFHAND_PLUGIN=/path/to/offhand.so."""
    path = os.environ.get("OFFHAND_PLUGIN")
    if not path:
        raise unittest.SkipTest("OFFHAND_PLUGIN is not set")
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    typed = ""
    for i in range(3):
        a = s.agent("one", 2)
        a.do("spawn", cmd=f"foot -a robot{i} {s.cat(f'agent{i}')}")
        window(a, f"robot{i}")
        a.do("mark", x=100, y=100, text="note")
        a.send("type", text="x" * 5000)
        a.send("drag", path="100,100:300,300", ms=3000)
        plugin("unload", path)
        s.human.type(f"human {i}\n")
        typed += f"human {i}\n"
        plugin("load", path)
        a.close()
        s.agents.clear()
    s.expect("human", typed)


def main():
    chosen = [t for t in TESTS if not sys.argv[1:] or t.__name__ in sys.argv[1:]]
    human, failed = Human(), 0
    for t in chosen:
        s, start, error = Session(human), time.time(), None
        try:
            t(s)
        except unittest.SkipTest as e:
            print(f"skip  {t.__name__}: {e}")
        except Exception:
            error = traceback.format_exc()
        try:
            s.close()
        except Exception:
            error = error or traceback.format_exc()
        failed += error is not None
        print(f"{'FAIL' if error else 'ok':5} {t.__name__:24} {time.time() - start:5.1f} s", flush=True)
        if error:
            print(error, flush=True)
    human.close()
    sys.exit(failed > 0)


if __name__ == "__main__":
    main()
