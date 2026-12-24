#!/usr/bin/env python3
"""A window and a dialog for it from another process, the way xdg-desktop-portal shows file dialogs.

dialog.py parent|dialog FOLDER    The dialog finds the window through FOLDER/handle and writes to FOLDER/entry.
"""

import sys

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("GdkWayland", "4.0")
from gi.repository import GdkWayland, Gio, GLib, Gtk  # noqa: E402, F401 - GdkWayland for the methods of the surface

ROLE, FOLDER = sys.argv[1:]


def write(name, text):
    with open(f"{FOLDER}/{name}", "w", encoding="utf-8") as f:
        f.write(text)


def activate(app):
    win = Gtk.ApplicationWindow(application=app, title=ROLE)
    win.set_default_size(400, 200)
    entry = Gtk.Entry()
    win.set_child(entry)
    if ROLE == "parent":
        win.present()
        win.get_surface().export_handle(lambda _surface, handle, *_: write("handle", handle))
    else:
        entry.connect("changed", lambda e: write("entry", e.get_text()))
        win.realize()
        with open(f"{FOLDER}/handle", encoding="utf-8") as f:
            win.get_surface().set_transient_for_exported(f.read())
        win.present()


GLib.set_prgname(f"test.{ROLE}")
app = Gtk.Application(application_id=f"test.{ROLE}", flags=Gio.ApplicationFlags.NON_UNIQUE)
app.connect("activate", activate)
app.run([])
