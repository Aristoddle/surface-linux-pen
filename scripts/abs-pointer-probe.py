#!/usr/bin/env python3
"""Does GNOME move the cursor for an absolute pointer device? Creates a raw uinput absolute pointer (ABS_X/Y on the
stylus grid 0..9600 x 0..7200, BTN_LEFT, wheel), jumps to two known points, and destroys it. Run as root."""
import fcntl, os, struct, sys, time

UI_SET_EVBIT, UI_SET_KEYBIT, UI_SET_RELBIT, UI_SET_ABSBIT = 0x40045564, 0x40045565, 0x40045566, 0x40045567
UI_DEV_CREATE, UI_DEV_DESTROY = 0x5501, 0x5502
EV_SYN, EV_KEY, EV_REL, EV_ABS = 0, 1, 2, 3

fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
for ev in (EV_KEY, EV_REL, EV_ABS):
    fcntl.ioctl(fd, UI_SET_EVBIT, ev)
fcntl.ioctl(fd, UI_SET_KEYBIT, 0x110)  # BTN_LEFT
fcntl.ioctl(fd, UI_SET_RELBIT, 8)      # REL_WHEEL
for a in (0, 1):
    fcntl.ioctl(fd, UI_SET_ABSBIT, a)
absmax = [0] * 64; absmax[0], absmax[1] = 9600, 7200
dev = struct.pack("80sHHHHi" + "i" * 256, b"Facet AbsProbe", 6, 0x1b96, 0x0001, 1, 0, *(absmax + [0] * 192))
os.write(fd, dev)
fcntl.ioctl(fd, UI_DEV_CREATE)
time.sleep(1.5)  # let udev + mutter add it


def ev(t, c, v):
    now = time.time()
    os.write(fd, struct.pack("llHHi", int(now), int(now % 1 * 1e6), t, c, v))


for x, y in [(2400, 1800), (7200, 5400), (4800, 3600)]:
    ev(EV_ABS, 0, x); ev(EV_ABS, 1, y); ev(EV_SYN, 0, 0)
    print(f"moved to {x},{y} -> expect ~{x * 2256 // 9600},{y * 1504 // 7200} px", flush=True)
    time.sleep(0.8)
fcntl.ioctl(fd, UI_DEV_DESTROY)
os.close(fd)
