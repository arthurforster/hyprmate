"""A second, independent input device (Linux uinput) that plays the human."""

import fcntl
import os
import struct
import subprocess
import time

EV_SYN, EV_KEY, EV_REL, EV_ABS = 0, 1, 2, 3
UI_SET_EVBIT, UI_SET_KEYBIT, UI_SET_RELBIT, UI_SET_ABSBIT = 0x40045564, 0x40045565, 0x40045566, 0x40045567
UI_DEV_SETUP, UI_ABS_SETUP, UI_DEV_CREATE, UI_DEV_DESTROY = 0x405C5503, 0x401C5504, 0x5501, 0x5502
PAUSE = 0.02 * float(os.environ.get("SLOW", "1"))  # between two keys
BUTTONS = {"left": 0x110, "right": 0x111, "middle": 0x112}
KEYS = {
    c: k for row, start in (("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44), ("1234567890", 2)) for k, c in enumerate(row, start)
}
KEYS |= {" ": 57, "\n": 28, "-": 12, ".": 52, ",": 51, "ctrl": 29, "shift": 42, "alt": 56, "super": 125, "esc": 1, "tab": 15, "f12": 88}


class Device:
    def __init__(self, name, setup):
        self.fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        setup(self.fd)
        fcntl.ioctl(self.fd, UI_DEV_SETUP, struct.pack("HHHH80sI", 3, 0x1234, 0x5678, 1, name.encode(), 0))
        fcntl.ioctl(self.fd, UI_DEV_CREATE)

    def emit(self, *events):
        for t, c, v in (*events, (EV_SYN, 0, 0)):
            os.write(self.fd, struct.pack("llHHi", 0, 0, t, c, v))

    def close(self):
        fcntl.ioctl(self.fd, UI_DEV_DESTROY)
        os.close(self.fd)


class Human:
    """Coordinates are fractions of the screen (0..1)."""

    def __init__(self):
        def keyboard(fd):
            fcntl.ioctl(fd, UI_SET_EVBIT, EV_KEY)
            for k in range(1, 128):
                fcntl.ioctl(fd, UI_SET_KEYBIT, k)

        def pointer(fd):
            fcntl.ioctl(fd, UI_SET_EVBIT, EV_KEY)
            fcntl.ioctl(fd, UI_SET_EVBIT, EV_ABS)
            for b in BUTTONS.values():
                fcntl.ioctl(fd, UI_SET_KEYBIT, b)
            for axis in (0, 1):
                fcntl.ioctl(fd, UI_SET_ABSBIT, axis)
                fcntl.ioctl(fd, UI_ABS_SETUP, struct.pack("HHiiiiii", axis, 0, 0, 0, 65535, 0, 0, 0))

        self.kb = Device("test-human-keyboard", keyboard)
        self.ptr = Device("test-human-pointer", pointer)
        time.sleep(1.5)  # udev, libinput

    def move(self, x, y):
        self.ptr.emit((EV_ABS, 0, int(x * 65535)), (EV_ABS, 1, int(y * 65535)))

    def button(self, down, which="left"):
        self.ptr.emit((EV_KEY, BUTTONS[which], int(down)))

    def click(self, x, y, which="left"):
        self.move(x, y)
        time.sleep(0.03)
        self.button(True, which)
        self.button(False, which)

    def key(self, combo):
        codes = [KEYS[k] for k in combo.split("+")]
        for c in codes:
            self.kb.emit((EV_KEY, c, 1))
        for c in reversed(codes):
            self.kb.emit((EV_KEY, c, 0))

    def type(self, text):
        for i, c in enumerate(text, 1):
            self.key(c)
            time.sleep(PAUSE)
            # The kernel keeps 64 events, 16 keys, for a Hyprland that is busy drawing. Its answer shows that
            # it is not any more.
            if i % 8 == 0:
                subprocess.run(["hyprctl", "version"], stdout=subprocess.DEVNULL, check=False)

    def close(self):
        self.kb.close()
        self.ptr.close()
