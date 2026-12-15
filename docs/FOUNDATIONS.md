# What Facet stands on

Facet is a thin layer. The hard work of making a Surface pen exist on Linux at all was done by these projects.

| Project | What Facet relies on it for |
|---|---|
| [linux-surface](https://github.com/linux-surface/linux-surface) | the patched kernel and drivers that make Surface hardware work on Linux, including the IPTS touch/pen digitizer driver |
| [iptsd](https://github.com/linux-surface/iptsd) | the userspace daemon that turns raw IPTS digitizer data into touch and stylus input devices. Facet reads the stylus device iptsd creates ("IPTSD Virtual Stylus") |
| [libwacom](https://github.com/linuxwacom/libwacom) | the tablet database desktops use to describe a pen. `packaging/libwacom/` adds an entry so GNOME shows Facet's clone as a Surface Pen |
| [libinput](https://gitlab.freedesktop.org/libinput/libinput) | reads Facet's uinput devices (tablet tool, absolute pointer, wheel, keyboard) and hands them to the compositor |
| Linux `evdev` / `uinput` | the kernel interfaces Facet grabs the stylus from and re-emits it through |
| [evdev (Rust crate)](https://github.com/emberian/evdev) | facetd's binding to evdev and uinput |
| [BlueZ](http://www.bluez.org/) | the pen's Bluetooth LE link, which carries only the top button |
| [GNOME Shell / Mutter](https://gitlab.gnome.org/GNOME/mutter) | the Wayland compositor Facet was measured against (pointer-aimed wheel delivery, tablet tool handling, screenshot UI) |
| [GTK 4](https://gitlab.gnome.org/GNOME/gtk) + [PyGObject](https://gitlab.gnome.org/GNOME/pygobject) | Facet Gym |
| [egui / eframe](https://github.com/emilk/egui) | the settings app |
| [serde](https://serde.rs/), [toml](https://github.com/toml-rs/toml) | the config and feed formats |

Two findings here belong upstream and are noted so they are not lost:

- **iptsd**: its udev rule starts the service on a device `add` event only. A large package upgrade re-triggers
  devices with `change`, which stops iptsd and never restarts it, so the pen and touch die until reboot.
- **winit** (0.30): no tablet-tool support on Wayland, so apps built on it get no pen input under GNOME. Running
  the app through XWayland is the workaround.
