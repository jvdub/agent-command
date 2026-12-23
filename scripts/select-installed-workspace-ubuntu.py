#!/usr/bin/env python3
"""Locate one visible GTK control inside the installed app's folder chooser."""
import sys
import pyatspi
from gi.repository import Atspi


def descendants(item):
    yield item
    for child in item:
        yield from descendants(child)


def main():
    pid, name, role = sys.argv[1:]
    dialogs = [
        child
        for app in pyatspi.Registry.getDesktop(0)
        if app.name == "agentic-command" and app.get_process_id() == int(pid)
        for child in app
        if child.name == "Open workspace"
        and child.getRoleName() == "file chooser"
        and child.getState().contains(pyatspi.STATE_SHOWING)
    ]
    if len(dialogs) != 1:
        raise RuntimeError("Expected one app-owned, visible workspace chooser")
    controls = [
        item
        for item in descendants(dialogs[0])
        if item.name == name and item.getRoleName() == role
        and item.getState().contains(pyatspi.STATE_SHOWING)
    ]
    if len(controls) != 1:
        raise RuntimeError("Expected one named, visible control in the chooser")
    rect = controls[0].queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
    if rect.x < 0 or rect.y < 0 or rect.width <= 0 or rect.height <= 0:
        raise RuntimeError("Chooser control is outside the accessible display")
    print(rect.x + rect.width // 2, rect.y + rect.height // 2)


if __name__ == "__main__":
    main()
