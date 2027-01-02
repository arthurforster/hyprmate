#!/usr/bin/env python3
"""End-to-end tests. Run inside a throw-away Hyprland session with the plugin loaded: they open
windows, type, and create a virtual keyboard and mouse. See docs/testing.md.

    tests/run.py [name ...]
"""

import base64
import glob
import itertools
import json
import os
import random
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import traceback
import unittest

import gi

from client import Agent, AgentError
from human import Human

gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf, GLib  # noqa: E402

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
        if ("hyprmate" in ctl("plugin", "list")) == (action == "load"):
            return True
        ctl("plugin", action, path)
        return False

    until(done, f"plugin {action}", 10)


def equal(a, b, what=""):
    assert a == b, f"{what}: {a!r} != {b!r}"


class Session:
    """Windows and files of one test."""

    def __init__(self, human):
        self.human, self.dir, self.agents, self.procs = human, tempfile.mkdtemp(prefix="hyprmate-"), [], []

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
        subprocess.run(["pkill", "-f", self.dir], check=False)  # helpers without a window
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


def key_repeat(rate):
    ctl("eval", f"hl.config({{ input = {{ repeat_rate = {rate} }} }})")


def refusal(agent, command, **args):
    """The error code, None if it worked."""
    try:
        agent.do(command, **args)
    except AgentError as e:
        return e.code


def refused(agent, code, command, **args):
    try:
        agent.do(command, **args)
    except AgentError as e:
        equal(e.code, code, command)
    else:
        raise AssertionError(f"{command} should have failed with {code}")


def hyprland_pid():
    return int(subprocess.run(["pidof", "Hyprland"], capture_output=True, text=True, check=True).stdout.split()[0])


def hyprland_memory():
    with open(f"/proc/{hyprland_pid()}/statm", encoding="ascii") as f:
        return int(f.read().split()[1]) * 4096 // 1_000_000


def window(agent, cls, timeout=8):
    return until(lambda: next((w for w in agent.do("windows") if cls in w["class"]), None), f"window {cls} for the agent", timeout)


@test
def foreign_dialog(s):
    """A dialog that a service opens for the agent's program, such as a file dialog of the portal, goes to the agent."""
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"python3 {HERE}/dialog.py parent {s.dir}")
    window(a, "test.parent", 15)
    until(lambda: s.file("handle"), "handle of the window")
    s.human.type("human ")
    s.run("python3", f"{HERE}/dialog.py", "dialog", s.dir)  # not a child of the agent's program
    window(a, "test.dialog", 15)
    s.human.type("types\n")
    a.do("type", text="report.txt")
    until(lambda: s.file("entry") == "report.txt", "text in the dialog", 15)
    s.expect("human", "human types\n")
    equal(query("activeworkspace")["id"], 1, "workspace")
    equal(query("activewindow")["class"], "human", "focus")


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

    def open_menu():
        count = len(app.log("menu opened"))
        a.do("click", **p)
        until(lambda: len(app.log("menu opened")) > count, "menu opened")
        assert a.do("settle", quiet=300, min=300, timeout=20000)["settled"] == "1", "menu drawn"

    open_menu()
    s.human.type("human")  # an open menu of the agent must not swallow the human's keys
    a.do("key", keys="Down Down Return")
    until(lambda: app.log("menu") and app.log("menu closed"), "menu item chosen with the keyboard")
    open_menu()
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
    centre = [(first["at"][i] + first["size"][i] * k) / m[side] * m["scale"] for i, side, k in ((0, "width", 0.5), (1, "height", 0.75))]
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
def human_drives_in(s):
    """The human's mouse enters a program in which the agent just holds a button."""
    app = GtkApp(s)
    a = s.agent("one", 2)
    a.do("spawn", cmd=app.command("test.shared", 2))
    until(lambda: len([w for w in a.do("windows") if "test.shared" in w["class"]]) == 2, "two windows", 20)
    first = next(c for c in query("clients") if c["title"] == "window 1")
    ctl("eval", f'hl.dispatch(hl.dsp.window.move({{ workspace = "1", follow = false, window = "address:{first["address"]}" }}))')
    s.human_window("foot", "-a", "human", "cat", cls="human")
    human, first = (next(c for c in query("clients") if c["title"] == t or c["class"] == t) for t in ("human", "window 1"))
    m = query("monitors")[0]

    def at(c, y):
        return (c["at"][0] + c["size"][0] / 2) / m["width"] * m["scale"], (c["at"][1] + c["size"][1] * y) / m["height"] * m["scale"]

    p = app.point(a, window(a, "test.shared"), "area", 2)
    for i in range(2):
        s.human.move(*at(human, 0.5))
        path = f"{p['x']},{p['y']}:{p['x'] + 60},{p['y'] + 20}"
        drag = a.send("drag", path=path, ms=9000)
        until(lambda n=i: len(app.log("down", 2)) == n + 1, "the agent holds the button")
        s.human.click(*at(first, 0.9))
        ok, reply, _ = a.wait(drag)
        assert not ok and reply["code"] == "busy", reply
        until(lambda n=i: len(app.log("up", 1)) == n + 1, "the human's click")
        equal(len(app.log("up", 2)), i + 1, "the agent's button is up")
    s.human.move(*at(human, 0.5))
    a.do("click", **p)
    until(lambda: len(app.log("up", 2)) == 3, "the agent goes on")


@test
def human_takes_window(s):
    """The human moves a window away while the agent drags in it: it is the human's from then on."""
    a = s.agent("one", 2)
    a.do("spawn", cmd="foot -a robot sh")
    w = window(a, "robot")
    s.human_window("foot", "-a", "human", "cat", cls="human")
    a.do("click", x=300, y=300)
    drag = a.send("drag", path="300,300:500,400", ms=9000)
    time.sleep(SLOW / 2)
    move = 'hl.dispatch(hl.dsp.window.move({{ workspace = "{}", follow = false, window = "address:{}" }}))'
    ctl("eval", move.format(1, w["addr"]))
    ok, reply, _ = a.wait(drag)
    assert not ok and reply["code"] == "busy", reply
    refused(a, "nowindow", "type", text="not here\n")

    ctl("eval", f'hl.dispatch(hl.dsp.focus({{ window = "address:{w["addr"]}" }}))')
    until(lambda: query("activewindow").get("class") == "robot", "the human uses the window")
    s.human.type("foot -a child cat\n")
    child = until(lambda: next((c for c in query("clients") if c["class"] == "child"), None), "a program started in it")
    equal(child["workspace"]["id"], 1, "workspace of the human's program")


@test
def clipboard(s):
    """What an agent copies does not replace what the human copied, not even in the same program."""
    need("wl-copy")
    app = GtkApp(s)
    s.run("wl-copy", "human")
    a = s.agent("one", 2)
    a.do("spawn", cmd=app.command("test.copy"))
    w = window(a, "test.copy")
    a.do("click", **app.point(a, w, "entry"))
    a.do("type", text="robot äöü")
    a.do("key", keys="ctrl+a ctrl+c End")
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    r = window(a, "robot")
    a.do("focus", win=r["addr"])
    a.do("key", keys="ctrl+shift+v Return")
    s.expect("agent", "robot äöü\n")

    # the human copies something else and changes the focus, the agent still has its own
    s.human_window("foot", "-a", "human", "sh", "-c", f"stty -icanon; exec cat > {s.dir}/human", cls="human")
    s.run("wl-copy", "newer")
    until(lambda: subprocess.run(["wl-paste", "-n"], check=False, capture_output=True, text=True).stdout == "newer", "the human copies")
    a.do("key", keys="ctrl+shift+v Return")
    s.expect("agent", "robot äöü\nrobot äöü\n")
    s.human.key("ctrl+shift+v")
    s.expect("human", "newer")  # a terminal pastes when it gets round to it, so nothing may be typed before
    equal(subprocess.run(["wl-paste", "-n"], check=False, capture_output=True, text=True).stdout, "newer", "the human's clipboard")


@test
def drag_and_drop(s):
    """Hyprland knows one drag and drop at a time, so it belongs to the human."""
    app = GtkApp(s)
    a = s.agent("one", 2)
    a.do("spawn", cmd=app.command("test.dnd"))
    p = app.point(a, window(a, "test.dnd"), "handle")
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    s.human.move(0.5, 0.5)
    a.do("drag", path=f"{p['x']},{p['y']}:{p['x'] + 80},{p['y'] + 5}:{p['x'] + 160},{p['y'] + 90}", ms=1500)
    until(lambda: app.log("drag end"), "GTK gives up the drag")
    s.human.click(0.4, 0.4)
    s.human.type("still mine\n")
    s.expect("human", "still mine\n")
    a.do("click", **app.point(a, window(a, "test.dnd"), "button"))
    until(lambda: app.log("clicked"), "the agent goes on")


def picture(path, kind, size):
    """A picture that hardly gets smaller, so that it does not fit into a pipe at once."""
    if kind == "pdf":
        with open(path, "wb") as f:
            f.write(b"%PDF-1.7\n")
        return
    noise = random.Random(SEED).randbytes(size * size * 3)
    pixels = GdkPixbuf.Pixbuf.new_from_bytes(GLib.Bytes.new(noise), GdkPixbuf.Colorspace.RGB, False, 8, size, size, size * 3)
    pixels.savev(path, kind, [], [])


@test
def paste(s):
    """Text arrives at once, without the human's clipboard."""
    need("wl-copy")
    app = GtkApp(s)
    s.run("wl-copy", "human")
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    text = "".join(f"{i} a line of a long text, äöü 你好\n" for i in range(4000))
    equal(a.do("paste", text=text, keys="ctrl+shift+v")["taken"], "1", "taken")
    until(lambda: s.file("agent") == text, "a long text", 20)
    equal(subprocess.run(["wl-paste", "-n"], check=False, capture_output=True, text=True).stdout, "human", "the human's clipboard")

    a.do("spawn", cmd=app.command("test.paste"))
    w = window(a, "test.paste")
    a.do("click", **app.point(a, w, "button"))
    equal(a.do("paste", text="nowhere")["taken"], "0", "a button takes no text")
    a.do("click", **app.point(a, w, "entry"))
    equal(a.do("paste", text="first")["taken"], "1", "taken by an entry")
    until(lambda: [x["text"] for x in app.log("text")][-1:] == ["first"], "inserted")
    a.do("key", keys="ctrl+v")  # it stays in the clipboard of the agent
    until(lambda: app.log("text")[-1]["text"] == "firstfirst", "inserted again")
    a.do("key", keys="ctrl+a ctrl+c")
    a.do("settle", quiet=500, min=500, timeout=20000)
    a.do("focus", win=window(a, "robot")["addr"])
    a.do("key", keys="ctrl+shift+v Return")  # and what a program copies replaces it
    until(lambda: s.file("agent") == text + "firstfirst\n", "copied after pasting")

    for bad in [{}, {"file": "relative"}, {"data": "/etc/hostname"}]:
        refused(a, "proto", "paste", **bad)
    for data, mime in [("/etc/hostname", "a b/c"), ("/dev/zero", "a/b"), ("/", "a/b")]:
        refused(a, "proto", "paste", data=data, mime=mime)
    refused(a, "failed", "paste", data="/does/not/exist", mime="image/png")
    refused(a, "nokey", "paste", text="a", keys="ctrl+nonsense")


def browser(s, command):
    """A browser on an invisible workspace: text, a native drop-down, buttons, scrolling."""
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"{command}file://{HERE}/page.html")

    def state():
        title = next((w["title"] for w in a.do("windows") if "state {" in w["title"]), None)
        return title and json.loads(title[title.index("{") : title.rindex("}") + 1])

    until(state, "page loaded", 40)
    a.do("settle", quiet=500, min=500, timeout=20000)  # browsers ignore input before the first picture
    w = a.do("windows")[0]

    def at(x, y):
        return {"x": float(w["x"]) + x, "y": float(w["y"]) + y}

    def pressed():
        a.do("click", **at(100, 150))
        time.sleep(0.5)
        return state()["clicks"]

    before = until(pressed, "ready for clicks", 15)
    a.do("click", **at(100, 30))
    s.human.type("human ")
    a.do("type", text="Grüße 你好 {}")
    try:
        until(lambda: state()["text"] == "Grüße 你好 {}", "text field", 15)  # Firefox is still starting
    except AssertionError as e:
        raise AssertionError(f"{e}: {state()}") from None
    a.do("key", keys="ctrl+a")
    equal(a.do("paste", text="one\ntwo 你好")["taken"], "1", "text taken")
    until(lambda: state()["text"] == "one two 你好", "pasted text")
    files = [("png", "image/png"), ("jpeg", "image/jpeg"), ("pdf", "application/pdf")]
    for kind, mime in files:
        path = f"{s.dir}/ä {kind}.{kind}"
        picture(path, kind, 300)
        content = {} if kind == "pdf" else {"data": path, "mime": mime}
        equal(a.do("paste", file=path, **content)["taken"], "1", f"{kind} taken")
        until(lambda k=kind: len(state()["files"]) >= [f[0] for f in files].index(k) + 1, f"{kind} arrives: {state()}")
    equal([f[0] for f in state()["files"]], [f[1] for f in files], "types of the files")
    a.do("click", **at(100, 150))
    until(lambda: state()["clicks"] > before, "button")
    a.do("click", **at(100, 90))
    time.sleep(SLOW)
    s.human.type("types\n")  # the open drop-down must survive this
    a.do("key", keys="Down Down Return")
    until(lambda: state()["choice"] == "three", "drop-down", 15)  # the first one takes Firefox long
    a.do("click", **at(100, 90))
    time.sleep(SLOW)
    a.do("key", keys="Up Return")
    a.do("scroll", **at(500, 300), dy=5)  # at once: must not get lost while the drop-down closes
    until(lambda: state()["choice"] == "two", "second choice")
    until(lambda: state()["scrolled"], "scrolled")
    assert state()["trusted"], "untrusted events"
    s.expect("human", "human types\n")
    equal(query("activewindow")["class"], "human", "focus")


@test
def chromium(s):
    need("chromium")
    # The password store may be a keyring that asks for a password, in a window that takes the human's focus.
    options = "--no-sandbox --test-type --no-first-run --password-store=basic --ozone-platform=wayland"
    browser(s, f"chromium {options} --user-data-dir={s.dir}/profile --app=")


@test
def firefox(s):
    need("firefox")
    os.mkdir(f"{s.dir}/profile")
    with open(f"{s.dir}/profile/user.js", "w") as f:
        f.write('user_pref("browser.aboutwelcome.enabled", false);\nuser_pref("datareporting.policy.dataSubmissionEnabled", false);\n')
    browser(s, f"firefox --no-remote --profile {s.dir}/profile --kiosk ")


@test
def qt(s):
    """A Qt editor: text, a shortcut, the menu of the right mouse button."""
    need("featherpad")
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    a = s.agent("one", 2)
    with open(f"{s.dir}/note.txt", "w") as f:
        f.write("first line\n")
    a.do("spawn", cmd=f"env QT_QPA_PLATFORM=wayland featherpad --standalone {s.dir}/note.txt")
    w = window(a, "featherpad", 30)
    a.do("settle", quiet=500, min=500, timeout=20000)
    center = {"x": float(w["x"]) + float(w["w"]) / 2, "y": float(w["y"]) + float(w["h"]) / 2}
    a.do("click", **center)
    a.do("key", keys="ctrl+End")
    a.do("type", text="Grüße 你好\n")
    a.do("click", button="right", **center)
    time.sleep(SLOW)
    s.human.type("human\n")
    a.do("key", keys="Escape ctrl+s")
    s.expect("note.txt", "first line\nGrüße 你好\n")
    s.expect("human", "human\n")


@test
def locked(s):
    """While the screen is locked agents can neither act nor read titles."""
    need("hyprlock")
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    w = window(a, "robot")
    a.do("subscribe", events="window")
    a.do("spawn", cmd=f"sh -c 'while ! pidof hyprlock; do sleep 0.1; done; sleep {3 * SLOW}; exec foot -a late -T secret sleep {SLOW}'")
    s.run("hyprlock", "--no-fade-in", "--immediate-render", "-c", f"{HERE}/hyprlock.conf")
    lock = s.procs[-1]

    def unlock():
        """Works only after it has drawn the lock screen. Not in quick succession, that can hang it."""
        lock.send_signal(signal.SIGUSR1)
        try:
            return lock.wait(SLOW) is not None
        except subprocess.TimeoutExpired:
            return False

    try:
        until(lambda: refusal(a, "windows") == "locked", "locked", 15)
        refused(a, "locked", "click", x=100, y=100)
        refused(a, "locked", "type", text="no")
        refused(a, "locked", "key", keys="Return")
        refused(a, "locked", "focus", win=w["addr"])
        refused(a, "locked", "spawn", cmd="foot")
        toggles(s, "super+shift+esc")
        until(lambda: any(c["class"] == "late" for c in query("clients")), "window behind the lock")
        until(lambda: a.do("info") and any(e.get("what") == "close" for _, e in a.events), "it closes behind the lock")
        assert "secret" not in str(a.events), a.events
    finally:
        until(unlock, "hyprlock ends", 20)
    until(lambda: refusal(a, "windows") is None, "unlocked")
    a.do("focus", win=w["addr"])
    a.do("type", text="yes\n")
    s.expect("agent", "yes\n")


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
    refused(a, "failed", "paste", text="this would need the human's clipboard")
    s.expect("agent", "hello X11 äö\nmore\n")
    s.expect("human", "human\n")
    equal(query("activewindow")["class"], "human", "focus")


@test
def x11_focus(s):
    """X11 has one keyboard focus. An agent that is done must not take it along."""
    a = s.agent("one", 2)
    a.do("spawn", cmd=f'xterm -class robot -u8 -e "{s.cat("agent")}"')
    window(a, "robot", 15)
    a.do("type", text="agent\n")
    s.human_window("xterm", "-class", "human", "-e", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    s.human.type("one\n")
    refused(a, "busy", "type", text="no\n")
    a.do("release")
    s.human.type("two\n")
    s.expect("human", "one\ntwo\n")
    s.expect("agent", "agent\n")


@test
def x11_two_agents(s):
    """Two agents take turns with the one keyboard focus of X11, word by word."""
    pairs = [(s.agent(name, ws), name) for name, ws in (("a", 2), ("b", 3))]
    for agent, name in pairs:
        agent.do("spawn", cmd=f'xterm -class robot{name} -u8 -e "{s.cat(name)}"')
        window(agent, f"robot{name}", 15)
    for i in range(4):
        for agent, reply in [(agent, agent.send("type", text=f"{name}{i} and more text\n")) for agent, name in pairs]:
            assert agent.wait(reply)[0]
    for _, name in pairs:
        s.expect(name, "".join(f"{name}{i} and more text\n" for i in range(4)))


@test
def window_dies(s):
    """A window that closes in the middle of a gesture must not leave buttons or keys pressed."""
    a, app = s.agent("one", 2), GtkApp(s)
    a.do("spawn", cmd=app.command("robot", 2))
    window(a, "robot", 30)
    until(lambda: len(a.do("windows")) == 2, "two windows", 15)
    victim, other = a.do("windows")
    middle = {k: float(victim[k]) + float(victim["w" if k == "x" else "h"]) / 2 for k in "xy"}
    a.do("down", **middle)
    a.do("close", win=victim["addr"])
    until(lambda: len(a.do("windows")) == 1, "one window")
    a.do("move", x=float(other["x"]) + 50, y=float(other["y"]) + 50)
    assert next(i for i in a.do("status") if i["name"] == "one"), "status"
    s.agent("two", 3)
    a.do("click", x=float(other["x"]) + 50, y=float(other["y"]) + 50)


@test
def whose_window(s):
    """A program that runs already opens a window for whoever asked for it."""
    s.run("foot", "--server")
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    a = s.agent("one", 2)
    a.do("spawn", cmd="sh -c 'sleep 0.2; footclient -a robot'")
    window(a, "robot")
    a.do("spawn", cmd="sleep 30")
    s.human.type("x")
    s.run("footclient", "-a", "mine")
    mine = until(lambda: next((c for c in query("clients") if c["class"] == "mine"), None), "the human's window")
    equal(mine["workspace"]["id"], 1, "workspace of the human's window")


@test
def monitor_unplugged(s):
    """The workspace moves to another monitor while the agent works."""
    ctl("eval", 'hl.monitor({ output = "T1", mode = "1000x600@60", position = "auto", scale = 1 })')
    ctl("output", "create", "headless", "T1")
    until(lambda: any(m["name"] == "T1" for m in query("monitors")), "second monitor")
    a = Agent("one")
    s.agents.append(a)
    equal(a.do("claim", ws=5, monitor="T1")["w"], "1000", "width")
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    a.do("move", x=900, y=500)
    pending = a.send("type", text="a" * 3000 + "\n")
    ctl("output", "remove", "T1")
    assert a.wait(pending)[0]
    where = until(lambda: next((i for i in [a.do("info")] if i["w"] != "1000"), None), "new monitor")
    # the same place, or the edge if the other monitor is smaller
    expected = tuple(str(min(v, int(where[side]) - 1)) for v, side in ((900, "w"), (500, "h")))
    equal((where["x"], where["y"]), expected, "pointer")
    a.do("click", x=200, y=200)
    a.do("type", text="b\n")
    s.expect("agent", "a" * 3000 + "\nb\n")


@test
def mixed_monitors(s):
    """Three more monitors, each with its own scale, one of them turned: a click lands where the picture shows the button."""
    screens = {"T1": (1280, 720, 1.6, 0), "T2": (1200, 900, 1, 0), "T3": (1200, 900, 1.5, 1)}
    client = Mcp(hyprmate())
    try:
        for name, (w, h, scale, transform) in screens.items():
            ctl(
                "eval",
                f'hl.monitor({{ output = "{name}", mode = "{w}x{h}@60", position = "auto", scale = {scale}, transform = {transform} }})',
            )
            ctl("output", "create", "headless", name)
            m = until(lambda n=name: next((m for m in query("monitors") if m["name"] == n), None), name)
            equal((m["width"], m["height"], m["scale"], m["transform"]), (w, h, scale, transform), name)
        for ws, (name, (w, h, scale, transform)) in enumerate(screens.items(), 5):
            app = GtkApp(s, name)
            starter = Agent(name)
            s.agents.append(starter)
            info = starter.do("claim", ws=ws, monitor=name)
            equal((info["monitor"], info["visible"]), (name, "0"), "a hidden workspace on this monitor")
            starter.do("spawn", cmd=app.command(f"test.{name}"))
            button = app.point(starter, window(starter, f"test.{name}", 15), "button")
            starter.close()  # its window stays, and with it the workspace

            client.tool("attach", workspace=str(ws))
            _, picture = client.tool("look")
            wide = (h if transform % 2 else w) / scale
            tall = (w if transform % 2 else h) / scale
            assert abs(picture.size[0] / picture.size[1] - wide / tall) < 0.01, f"{name}: picture {picture.size}"
            factor = picture.size[0] / wide
            client.tool("act", actions=[{"action": "click", "x": button["x"] * factor, "y": button["y"] * factor}])
            until(lambda app=app: len(app.log("clicked")) == 1, f"click on {name}")
    finally:
        client.close()
        for name in screens:
            ctl("output", "remove", name)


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
    ctl("eval", "hl.config({ plugin = { hyprmate = { grace_ms = 5000 } } })")
    try:
        s.human.click(0.5, 0.5)
        s.human.type("human")
        until(lambda: a.do("info")["user_here"] == "1", "Hyprland has seen the human")
        start = time.time()
        reply = a.do("type", text=" agent\n")
    finally:
        ctl("eval", "hl.config({ plugin = { hyprmate = { grace_ms = 1200 } } })")
    assert reply.get("user") == "1" and time.time() - start > 1, reply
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
    c = Agent("three")
    s.agents.append(c)
    refused(c, "claimed", "claim", ws=2)


@test
def stop_and_resume(s):
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    pending = a.send("type", text="x" * 20000)
    ctl("hyprmate", "stop")
    ok, reply, _ = a.wait(pending)
    assert not ok and reply["code"] == "stopped", reply
    refused(a, "stopped", "type", text="no")
    ctl("hyprmate", "resume")
    a.do("key", keys="Return")


class Configuration:
    """The file that the running Hyprland reads, with changes that are taken back."""

    def __init__(self):
        with open(f"/proc/{hyprland_pid()}/cmdline", encoding="utf-8") as f:
            args = f.read().split("\0")
        self.path = next((v for a, v in itertools.pairwise(args) if a in ("-c", "--config")), "")
        if not os.access(self.path, os.W_OK):
            raise unittest.SkipTest("only if Hyprland was started with --config and a file that can be changed")
        with open(self.path, encoding="utf-8") as f:
            self.text = f.read()

    def __enter__(self):
        return self

    def add(self, line):
        with open(self.path, "w", encoding="utf-8") as f:
            f.write(f"{self.text}\n{line}\n")
        ctl("reload")

    def __exit__(self, *_):
        self.add("")


def stop_key(state, key="SUPER + SHIFT + Escape"):
    until(lambda: f"stop key: {key} ({state})" in ctl("hyprmate", "status"), f"stop key {key} is {state}")


def toggles(s, combo):
    for state in ("(stopped)", "(running)"):
        s.human.key(combo)
        until(lambda want=state: want in ctl("hyprmate", "status"), f"{state} after {combo}")
        time.sleep(0.1)  # a second press within 50 ms does not count


@test
def stop_key_is_there(s):
    """Without any configuration, after reloads, and never against the user's own configuration."""
    options = "if hl.plugin.hyprmate then hl.config({{ plugin = {{ hyprmate = {{ stop_key = {} }} }} }}) end".format
    own = 'hl.bind("SUPER + SHIFT + Escape", function() {} end)'.format
    with Configuration() as c:
        c.add("")
        stop_key("active")
        toggles(s, "super+shift+esc")
        ctl("eval", 'hl.dispatch(hl.dsp.submap("other"))')
        toggles(s, "super+shift+esc")
        ctl("eval", 'hl.dispatch(hl.dsp.submap("reset"))')
        c.add("this is not Lua")
        stop_key("active")
        toggles(s, "super+shift+esc")
        equal(ctl("binds").count("hyprmate: stop"), 1, "binds")

        c.add(options('"SUPER + F12"'))
        stop_key("active", "SUPER + F12")
        toggles(s, "super+f12")
        c.add(options('""'))
        stop_key("off", "")
        c.add(options('"SUPER + + F12"'))
        stop_key("invalid", "SUPER + + F12")
        c.add(options('"SUPER + NoSuchKey"'))
        stop_key("invalid", "SUPER + NoSuchKey")

        # The user's own bind wins, in whatever order it is written.
        c.add('hl.bind("SHIFT + SUPER + escape", function() hl.plugin.hyprmate.stop() end)')
        stop_key("taken")
        s.human.key("super+shift+esc")
        until(lambda: "(stopped)" in ctl("hyprmate", "status"), "the user's own bind")
        ctl("hyprmate", "resume")
        # The bind that the README used to recommend, once in the file and once added later: pressed once, toggled once.
        c.add(own("hl.plugin.hyprmate.toggle()"))
        stop_key("taken")
        toggles(s, "super+shift+esc")
        c.add("")
        stop_key("active")
        ctl("eval", own("hl.plugin.hyprmate.toggle()"))
        toggles(s, "super+shift+esc")
    stop_key("active")


@test
def setup_command(s):
    """`hyprmate setup` on a running Hyprland, and back."""
    run, path = hyprmate(), os.environ.get("HYPRMATE_PLUGIN")
    if not path:
        raise unittest.SkipTest("HYPRMATE_PLUGIN is not set")
    with Configuration() as c:
        os.mkdir(f"{s.dir}/bin")
        with open(f"{s.dir}/bin/claude", "w", encoding="utf-8") as f:
            f.write(f'#!/bin/sh\necho "$*" >> {s.dir}/calls\n')
        os.chmod(f"{s.dir}/bin/claude", 0o755)
        env = os.environ | {"HOME": s.dir, "PATH": f"{s.dir}/bin:{os.environ['PATH']}"}

        def setup(*args):
            r = subprocess.run([run, "setup", "--config", c.path, *args], env=env, capture_output=True, text=True, check=False)
            return r.stdout + r.stderr

        plugin("unload", path)
        try:
            out = setup("--plugin", path)
            assert "[ok]   plugin answers" in out and "[ok]   stop key: SUPER + SHIFT + Escape" in out, out
            equal(ctl("configerrors").strip(), "", "errors of the configuration")
            s.agent("one", 2)
            assert "nothing to change" in setup("--plugin", path)
            out = setup("--undo")
            until(lambda: "hyprmate" not in ctl("plugin", "list"), "plugin unloaded")
            with open(c.path, encoding="utf-8") as f:
                equal(f.read(), c.text, "configuration")
            with open(f"{s.dir}/calls", encoding="utf-8") as f:
                equal([line.split()[:2] for line in f], [["mcp", "add"], ["mcp", "add"], ["mcp", "remove"]], "calls of claude")
        finally:
            for left in glob.glob(f"{glob.escape(c.path)}.backup-*") + glob.glob(f"{glob.escape(os.path.dirname(c.path))}/hyprmate.lua"):
                os.remove(left)
            s.agents.clear()
            plugin("load", path)


@test
def held_key(s):
    """Applications repeat a key themselves: stop and cancel must let go of it."""
    key_repeat(25)
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a robot sh -c 'stty -icanon -echo; exec cat > {s.dir}/agent'")
    window(a, "robot")
    for command in (lambda: ctl("hyprmate", "stop"), lambda: a.do("cancel")):
        a.send("key", keys="b", hold=9000)
        before = len(s.file("agent"))
        until(lambda n=before: len(s.file("agent")) > n + 2, "the key repeats")
        command()
        time.sleep(1 * SLOW)
        count = len(s.file("agent"))
        time.sleep(1 * SLOW)
        equal(len(s.file("agent")), count, "characters after letting go")
        ctl("hyprmate", "resume")
    key_repeat(0)


@test
def last_words(s):
    """`echo "1 stop" | nc -U ...`: a command counts even if the connection closes right after it."""
    os.kill(hyprland_pid(), signal.SIGSTOP)  # so that it sees the command and the end together
    try:
        a = Agent("one", hello=False)
        a.sock.sendall(b"1 stop\n")
        a.close()
    finally:
        os.kill(hyprland_pid(), signal.SIGCONT)
    until(lambda: "(stopped)" in ctl("hyprmate", "status"), "stopped")
    ctl("hyprmate", "resume")


@test
def two_scripts(s):
    """Together two agents need more special characters than there are spare keys."""
    texts = {
        "a": "Съешь же ещё этих мягких французских булок, да выпей чаю. " * 4,
        "b": "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία. 你好世界。" * 4,
    }
    agents = [s.agent("one", 2), s.agent("two", 3)]
    for agent, name in zip(agents, texts, strict=True):
        agent.do("spawn", cmd=f"foot -a robot{name} {s.cat(name)}")
        window(agent, f"robot{name}")
    ids = [agent.send("type", text=text + "\n") for agent, text in zip(agents, texts.values(), strict=True)]
    assert all(agent.wait(i)[0] for agent, i in zip(agents, ids, strict=True))
    for name, text in texts.items():
        s.expect(name, text + "\n")


@test
def text_stays(s):
    """When the window closes, the rest of a text must not go to the next one."""
    a = s.agent("one", 2)
    a.do("spawn", cmd=f"foot -a other {s.cat('other')}")
    other = window(a, "other")
    a.do("spawn", cmd="foot -a victim sleep 1000")
    victim = window(a, "victim")
    a.do("focus", win=victim["addr"])
    typing = a.send("type", text="rm -rf something\n" * 20000)
    subprocess.run(["kill", "-9", victim["pid"]], check=True)
    ok, reply, _ = a.wait(typing)
    assert not ok and reply["code"] == "nowindow", reply
    refused(a, "nowindow", "type", text="x\n")
    refused(a, "nowindow", "key", keys="Return")
    a.do("focus", win=other["addr"])
    a.do("type", text="on purpose\r\nsecond line\n")
    s.expect("other", "on purpose\nsecond line\n")


@test
def capital_letters(s):
    """Ctrl+C means the key C, not Ctrl+Shift+C."""
    a = s.agent("one", 2)
    script = f"trap 'echo interrupted >> {s.dir}/log' INT; echo ready >> {s.dir}/log; while true; do sleep 0.2; done"
    a.do("spawn", cmd=f"foot -a robot sh -c {shlex.quote(script)}")
    window(a, "robot")
    until(lambda: s.file("log"), "shell")
    a.do("key", keys="Ctrl+C")
    s.expect("log", "ready\ninterrupted\n")


@test
def late_menu(s):
    """A menu that opens long after the click, while another agent types a lot, still belongs to the agent."""
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    app, a, b = GtkApp(s), s.agent("one", 2), s.agent("two", 3)
    a.do("spawn", cmd=f"foot -a writer {s.cat('writer')}")
    b.do("spawn", cmd=app.command("test.robot"))
    window(a, "writer")
    p = app.point(b, window(b, "test.robot", 15), "menu")
    pid = next(c["pid"] for c in query("clients") if c["class"] == "test.robot")
    os.kill(pid, signal.SIGSTOP)
    b.do("click", **p)
    a.do("type", text="x" * 700)
    os.kill(pid, signal.SIGCONT)
    until(lambda: app.log("menu opened"), "menu opened", 15)
    s.human.type("human\n")
    s.expect("human", "human\n")


@test
def watching(s):
    """A connection that only watches learns when the workspace is shown and hidden."""
    a = s.agent("one", 2)
    w = Agent(hello=False)
    s.agents.append(w)
    w.do("watch", ws=2)
    for workspace, visible in ((2, "1"), (1, "0")):
        ctl("eval", f"hl.dispatch(hl.dsp.focus({{ workspace = {workspace} }}))")
        until(
            lambda v=visible: w.do("status") and [e["visible"] for kind, e in w.events if kind == "geometry"][-1:] == [v],
            f"visible={visible}",
        )
        for shape in ("box", "circle", "arrow"):
            a.do("mark", x=100, y=100, text="note", shape=shape, ms=500 * SLOW)


@test
def errors(s):
    a = Agent("one")
    s.agents.append(a)
    refused(a, "noclaim", "click", x=1, y=1)
    a.do("claim", ws=2)
    for code, command, args in (
        ("outside", "click", {"x": 99999, "y": 1}),
        ("nowindow", "click", {"x": 100, "y": 100}),
        ("proto", "click", {"x": "nan", "y": 1}),
        ("nokey", "key", {"keys": "ctrl+nonsense"}),
        ("nowindow", "type", {"text": "x"}),
        ("nowindow", "focus", {"win": "0x1"}),
        ("proto", "fly", {}),
        ("proto", "click", {f"k{i}": 1 for i in range(50)}),
    ):
        refused(a, code, command, **args)
    b = Agent("evil\x1b[31m\nagent")
    s.agents.append(b)
    assert "\x1b" not in ctl("hyprmate", "status") and "evil" in ctl("hyprmate", "status"), "control characters in a name"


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
        "paste",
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
        "file",
        "data",
        "mime",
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
    until(lambda: "running" in ctl("hyprmate", "status"), "Hyprland answers", 10)
    for a in s.agents[1:]:
        a.close()
    b = until(lambda: s.agent("after", 2), "a new agent")
    b.do("info")


@test
def never_reads(s):
    """A client that does not read its replies must not fill the compositor's memory."""
    before = hyprland_memory()
    a = Agent("deaf", timeout=5)
    s.agents.append(a)
    try:
        for _ in range(400):
            a.sock.sendall(b"1 status\n" * 1000)
    except OSError:
        pass
    until(lambda: "running" in ctl("hyprmate", "status"), "Hyprland answers", 20)
    assert hyprland_memory() - before < 30, f"{hyprland_memory() - before} MB more"


@test
def limits(s):
    """Too many connections, commands and marks."""
    before = hyprland_memory()
    crowd = [Agent(hello=False) for _ in range(100)]
    until(lambda: "running" in ctl("hyprmate", "status"), "Hyprland answers")
    for c in crowd:
        c.close()

    a = until(lambda: s.agent("one", 1), "claim after the crowd")
    ids = [a.send("settle", quiet=60000, min=60000, timeout=60000)] + [a.send("info") for _ in range(1000)]
    codes = [a.wait(i)[1].get("code") for i in ids[500:]]
    equal(set(codes), {"failed"}, "commands beyond the limit")
    a.do("cancel")

    a.do("spawn", cmd=f"foot -a robot {s.cat('agent')}")
    window(a, "robot")
    a.do("drag", path=":".join(f"{200 + i % 300},{200 + i % 200}" for i in range(5000)))

    for _ in range(50):
        a.do("mark", x=10, y=10, w=1e300, h=1e300, text="ä" * 100_000, ms=3000)
    until(lambda: "running" in ctl("hyprmate", "status"), "Hyprland answers")
    assert hyprland_memory() - before < 100, f"{hyprland_memory() - before} MB more"


@test
def reload_plugin(s):
    """Unloading while agents are at work; needs HYPRMATE_PLUGIN=/path/to/hyprmate.so."""
    path = os.environ.get("HYPRMATE_PLUGIN")
    if not path:
        raise unittest.SkipTest("HYPRMATE_PLUGIN is not set")
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    typed = ""
    for i in range(3):
        a = s.agent("one", 2)
        a.do("spawn", cmd=f"foot -a robot{i} {s.cat(f'agent{i}')}")
        window(a, f"robot{i}")
        for shape in ("box", "circle", "arrow"):
            a.do("mark", x=100, y=100, text="note", shape=shape)
        a.send("type", text="x" * 5000)
        a.send("drag", path="100,100:300,300", ms=3000)
        plugin("unload", path)
        s.human.type(f"human {i}\n")
        typed += f"human {i}\n"
        plugin("load", path)
        a.close()
        s.agents.clear()
    s.expect("human", typed)

    ctl("hyprmate", "stop")
    plugin("unload", path)
    plugin("load", path)
    a = s.agent("one", 2)
    refused(a, "stopped", "click", x=100, y=100)
    ctl("hyprmate", "resume")


@test
def second_copy(s):
    """Loading another copy fails cleanly and leaves the first one alone."""
    path = os.environ.get("HYPRMATE_PLUGIN")
    if not path:
        raise unittest.SkipTest("HYPRMATE_PLUGIN is not set")
    shutil.copy(path, f"{s.dir}/copy.so")
    ctl("plugin", "load", f"{s.dir}/copy.so")
    time.sleep(1 * SLOW)
    equal(ctl("plugin", "list").count("Plugin hyprmate"), 1, "plugins")
    s.agent("one", 2)


class Mcp:
    """`hyprmate mcp` with a client that does what Claude Code does."""

    def __init__(self, program, **env):
        self.proc = subprocess.Popen([program, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=os.environ | env)
        self.last = 0
        info = self.request("initialize", protocolVersion="2025-06-18", capabilities={}, clientInfo={"name": "robot", "version": "1"})
        equal(info["serverInfo"]["name"], "hyprmate", "server")
        self.send(method="notifications/initialized")

    def send(self, **message):
        self.proc.stdin.write(json.dumps({"jsonrpc": "2.0"} | message) + "\n")
        self.proc.stdin.flush()

    def request(self, method, **params):
        self.last += 1
        self.send(id=self.last, method=method, params=params)
        while (reply := json.loads(self.proc.stdout.readline())).get("id") != self.last:
            pass
        return reply["result"]

    def tool(self, name, **arguments):
        """Text and picture of a tool's answer."""
        result = self.request("tools/call", name=name, arguments=arguments)
        texts = " ".join(c["text"] for c in result["content"] if c["type"] == "text")
        assert not result.get("isError"), f"{name}: {texts}"
        pictures = [Picture(base64.b64decode(c["data"])) for c in result["content"] if c["type"] == "image"]
        return texts, pictures[0] if pictures else None

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(10 * SLOW)


class Picture:
    def __init__(self, data):
        loader = GdkPixbuf.PixbufLoader()
        loader.write(data)
        loader.close()
        self.pixels = loader.get_pixbuf()
        self.size = self.pixels.get_width(), self.pixels.get_height()

    def share(self, color):
        """How much of the picture has roughly this colour, 0 to 1."""
        data, pixel, stride = self.pixels.get_pixels(), self.pixels.get_n_channels(), self.pixels.get_rowstride()
        w, h = self.size
        spots = [data[i : i + 3] for y in range(0, h, 7) for i in range(y * stride, y * stride + w * pixel, 7 * pixel)]
        return sum(all(abs(a - b) < 12 for a, b in zip(spot, color, strict=True)) for spot in spots) / len(spots)


def need(*programs):
    for p in programs:
        if not shutil.which(p):
            raise unittest.SkipTest(f"{p} is not installed")


def hyprmate():
    program = os.environ.get("HYPRMATE", "hyprmate")
    if not shutil.which(program):
        raise unittest.SkipTest("hyprmate is not in the PATH and HYPRMATE is not set")
    return program


def colored(s, name, color):
    """A terminal with a background of its own that writes what is typed to a file."""
    osc = "\\033]11;#{:02x}{:02x}{:02x}\\007".format(*color)
    return f"""foot -a {name} sh -c 'printf "{osc}"; stty -echo; exec cat > {s.dir}/{name}'"""


@test
def program(s):
    """The real chain: MCP client, driver, plugin, windows, picture. The human types meanwhile."""
    red, blue = (192, 32, 64), (32, 64, 192)
    s.human_window("foot", "-a", "human", "sh", "-c", f"exec cat > {s.dir}/human", cls="human")
    one, two = Mcp(hyprmate()), Mcp(hyprmate())
    try:
        one.tool("attach", workspace="2")
        two.tool("attach", workspace="empty")
        for client, name, color in ((one, "red", red), (two, "blue", blue)):
            client.tool("launch", command=colored(s, name, color), wait_ms=60000)
            _, picture = client.tool("look", wait_ms=1000)
            until(lambda c=client, k=color: c.tool("look")[1].share(k) > 0.8, f"the {name} window in the picture")
        s.human.type("human ")
        w, h = picture.size
        for client, name in ((one, "red"), (two, "blue")):
            typing = [
                {"action": "click", "x": w / 2, "y": h / 2},
                {"action": "type", "text": f"I am {name}: äöü 你好 {{}}"},
                {"action": "key", "keys": "Return"},
                {"action": "paste", "text": f"pasted by {name}", "keys": "ctrl+shift+v"},
                {"action": "key", "keys": "Return"},
            ]
            text, _ = client.tool("act", actions=typing)
            assert "fail" not in text.lower(), text
        s.human.type("still here\n")
        s.expect("red", "I am red: äöü 你好 {}\npasted by red\n")
        s.expect("blue", "I am blue: äöü 你好 {}\npasted by blue\n")
        s.expect("human", "human still here\n")
        assert "red" in one.tool("windows")[0] and "blue" not in one.tool("windows")[0]
        one.tool("annotate", x=10, y=10, w=100, h=50, text="look here")
        status = one.tool("status")[0]
        assert status.count("workspace") == 2, status
        one.tool("detach")
    finally:
        one.close()
        two.close()
    equal(query("activeworkspace")["id"], 1, "workspace of the human")
    until(lambda: "agent" not in ctl("hyprmate", "status"), "agents gone")


@test
def viewer(s):
    """`hyprmate shot`, `view` and `record` of a hidden workspace."""
    need("ffmpeg")
    green, run = (32, 160, 64), hyprmate()
    a = s.agent("one", 2)
    a.do("spawn", cmd=colored(s, "green", green))
    window(a, "green")

    def share(workspace):
        """A busy Hyprland may not deliver a picture in time; then the next attempt counts."""
        shot = subprocess.run([run, "shot", workspace, "-o", "-"], capture_output=True, check=False)
        if shot.returncode:
            print(f"shot of {workspace}: {shot.stderr.decode().strip()}")
            return 0
        return Picture(shot.stdout).share(green)

    until(lambda: share("2") > 0.8, "the window in the picture")
    s.run(run, "view", "2")
    until(lambda: len(query("clients")) == 2, "the viewer's window", 10)
    until(lambda: share("1") > 0.4, "the workspace in the viewer", 10)
    if shutil.which("ffmpeg"):
        video = f"{s.dir}/video.mp4"
        recording = subprocess.Popen([run, "record", "2", "-o", video, "--seconds", "4", "--fps", "5"], stderr=subprocess.DEVNULL)
        while recording.poll() is None:
            a.do("type", text="x")
            time.sleep(0.2)
        equal(recording.returncode, 0, "record")
        frame = subprocess.run(
            ["ffmpeg", "-nostdin", "-loglevel", "error", "-i", video, "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"],
            capture_output=True,
            check=True,
        )
        assert Picture(frame.stdout).share(green) > 0.8, "colours of the video"


@test
def symbol(s):
    """The symbol in a real bar: it comes and goes with the agents, a click on it stops them, and its menu shows them."""
    need("waybar", "dbus-daemon", "busctl")
    bus = f"unix:path={s.dir}/bus"
    s.run("dbus-daemon", "--session", "--nofork", "--nopidfile", "--address", bus)
    until(lambda: os.path.exists(f"{s.dir}/bus"), "the session bus")
    with open(f"{s.dir}/bar.json", "w", encoding="utf-8") as f:
        json.dump({"layer": "top", "height": 40, "modules-right": ["tray"], "tray": {"icon-size": 32}}, f)
    with open(f"{s.dir}/bar.css", "w", encoding="utf-8") as f:
        f.write("* { margin: 0; padding: 0; }")
    s.run("env", f"DBUS_SESSION_BUS_ADDRESS={bus}", "waybar", "-c", f"{s.dir}/bar.json", "-s", f"{s.dir}/bar.css")

    def busctl(*args):
        o = subprocess.run(["busctl", "--address", bus, "--json=short", *args], capture_output=True, text=True, check=False)
        return json.loads(o.stdout or "null")

    def named(name):
        return next((n["name"] for n in busctl("list", "--acquired") or [] if n["name"].startswith(f"org.kde.{name}")), None)

    def menu(item):
        entries = busctl("call", item, "/MenuBar", "com.canonical.dbusmenu", "GetLayout", "iias", "0", "9", "0")["data"][1][2]
        return {e["data"][1]["label"]["data"]: e["data"][0] for e in entries if "label" in e["data"][1]}

    until(lambda: named("StatusNotifierWatcher"), "the bar", 15)
    client = Mcp(hyprmate(), DBUS_SESSION_BUS_ADDRESS=bus)
    assert not named("StatusNotifierItem"), "no symbol without an agent"
    client.tool("attach", workspace="2")
    item = until(lambda: named("StatusNotifierItem"), "the symbol")
    equal(list(menu(item)), ["Watch claude on workspace 2", "Stop all agents"], "menu")

    m = query("monitors")[0]
    x, y = 1 - 16 * m["scale"] / m["width"], 20 * m["scale"] / m["height"]
    time.sleep(0.5 * SLOW)  # the bar draws it
    for state in ("(stopped)", "(running)"):
        s.human.click(x, y)
        until(lambda state=state: state in ctl("hyprmate", "status"), f"a click on the symbol: {state}")
        time.sleep(0.6)  # sooner it would be a double click, which counts as one

    # The menu follows what happens in Hyprland.
    other = s.agent("other_one", 3)
    until(lambda: "Watch other__one on workspace 3" in menu(item), "a second agent")
    other.do("claim", ws=4)
    until(lambda: "Watch other__one on workspace 4" in menu(item), "another workspace")
    other.close()
    until(lambda: len(menu(item)) == 2, "one agent less")

    entry = str(menu(item)["Watch claude on workspace 2"])
    busctl("call", item, "/MenuBar", "com.canonical.dbusmenu", "Event", "isvu", entry, "clicked", "i", "0", "0")
    until(lambda: any(c["class"] == "hyprmate" for c in query("clients")), "the live view", 10)
    client.close()
    until(lambda: not named("StatusNotifierItem"), "no symbol without an agent")


class HyprlandLog:
    """What Hyprland writes from now on. Kept for a failed test if HYPRMATE_TEST_LOGS names a folder."""

    def __init__(self):
        self.folder = os.environ.get("HYPRMATE_TEST_LOGS")
        self.path = "{XDG_RUNTIME_DIR}/hypr/{HYPRLAND_INSTANCE_SIGNATURE}/hyprland.log".format(**os.environ)
        self.start = os.path.getsize(self.path) if self.folder and os.path.exists(self.path) else 0

    def keep(self, name):
        if not self.folder:
            return
        parts = [f"{what}: {ctl(what)}" for what in ("activewindow", "cursorpos", "clients", "layers")]
        if os.path.exists(self.path):
            with open(self.path, encoding="utf-8", errors="replace") as f:
                f.seek(self.start)
                parts.append(f.read())
        text = "\n".join(parts)
        for serial in filter(None, (m["serial"] for m in query("monitors"))):
            text = text.replace(serial, "SERIAL")
        with open(f"{self.folder}/{name}.log", "w", encoding="utf-8") as f:
            f.write(text)


def main():
    if unknown := set(sys.argv[1:]) - {t.__name__ for t in TESTS}:
        sys.exit(f"no such test: {', '.join(sorted(unknown))}")
    chosen = [t for t in TESTS if not sys.argv[1:] or t.__name__ in sys.argv[1:]]
    # A terminal that hangs for a moment catches up on key repeats before it sees that the key was released.
    key_repeat(0)
    human, failed = Human(), 0
    Session(human).close()  # what an interrupted run has left behind
    for t in chosen:
        s, start, error, log = Session(human), time.time(), None, HyprlandLog()
        try:
            ctl("eval", "hl.dispatch(hl.dsp.focus({ workspace = 1 }))")
            t(s)
        except unittest.SkipTest as e:
            print(f"skip  {t.__name__}: {e}")
        except Exception:
            error = traceback.format_exc()
            log.keep(t.__name__)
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
