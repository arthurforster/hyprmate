#!/usr/bin/env python3
"""GTK 4 window that writes every input it receives to a file, one JSON object per line.

app.py LOGFILE [app-id] [windows]
"""

import json
import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gio, GLib, Gtk  # noqa: E402

LOG = open(sys.argv[1], "a", buffering=1, encoding="utf-8")  # noqa: SIM115 - open as long as the program runs
APP_ID = sys.argv[2] if len(sys.argv) > 2 else "test.app"
WINDOWS = int(sys.argv[3]) if len(sys.argv) > 3 else 1


def activate(app):
    for n in range(1, WINDOWS + 1):
        window(app, n)


def window(app, n):
    def log(event, **values):
        LOG.write(json.dumps({"window": n, "event": event, **values}, ensure_ascii=False) + "\n")

    win = Gtk.ApplicationWindow(application=app, title=f"window {n}")
    win.set_default_size(600, 400)

    def add_action(name):
        action = Gio.SimpleAction.new(name, None)
        action.connect("activate", lambda *_: log("menu", item=name))
        win.add_action(action)

    menu = Gio.Menu()
    for name in ("first", "second", "third"):
        add_action(name)
        menu.append(name, f"win.{name}")

    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
    button = Gtk.Button(label="button", height_request=60)
    button.connect("clicked", lambda *_: log("clicked"))
    box.append(button)
    menu_button = Gtk.MenuButton(label="menu", menu_model=menu, height_request=60)
    menu_button.get_popover().connect("map", lambda _: log("menu opened"))
    menu_button.get_popover().connect("unmap", lambda _: log("menu closed"))
    box.append(menu_button)
    entry = Gtk.Entry(height_request=60)
    entry.connect("changed", lambda e: log("text", text=e.get_text()))
    box.append(entry)
    scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
    scale.set_size_request(-1, 60)
    scale.connect("value-changed", lambda s: log("scale", value=s.get_value()))
    box.append(scale)

    area = Gtk.DrawingArea(vexpand=True, hexpand=True)
    box.append(area)
    click = Gtk.GestureClick(button=0)

    def pressed(gesture, count, x, y):
        ctrl = bool(gesture.get_current_event_state() & Gdk.ModifierType.CONTROL_MASK)
        log("press", button=gesture.get_current_button(), count=count, x=x, y=y, ctrl=ctrl)

    click.connect("pressed", pressed)
    click.connect("released", lambda g, count, x, y: log("release", button=g.get_current_button()))
    area.add_controller(click)
    motion = Gtk.EventControllerMotion()
    motion.connect("enter", lambda *_: log("enter"))
    motion.connect("leave", lambda *_: log("leave"))
    area.add_controller(motion)
    scroll = Gtk.EventControllerScroll(flags=Gtk.EventControllerScrollFlags.BOTH_AXES)
    scroll.connect("scroll", lambda _c, dx, dy: log("scroll", dx=dx, dy=dy))
    area.add_controller(scroll)

    win.set_child(box)

    last = {}

    def layout(*_):
        # centres of the widgets inside the surface, for the test to click on
        if area.get_width() < 10:
            return True
        ox, oy = win.get_surface_transform()
        centres = {}
        for name, w in (("button", button), ("menu", menu_button), ("entry", entry), ("scale", scale), ("area", area)):
            _, b = w.compute_bounds(win)
            centres[name] = [ox + b.get_x() + b.get_width() / 2, oy + b.get_y() + b.get_height() / 2, b.get_width()]
        if centres != last:
            last.clear()
            last.update(centres)
            log("layout", **centres)
        return True

    GLib.timeout_add(200, layout)
    win.connect("notify::is-active", lambda w, _p: log("active", value=w.is_active()))
    win.present()


GLib.set_prgname(APP_ID)
app = Gtk.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.NON_UNIQUE)
app.connect("activate", activate)
app.run([])
