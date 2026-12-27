"""A desktop portal that only knows light or dark. Reads "light" or "dark" lines from the FIFO given."""
import os
import sys

from gi.repository import Gio, GLib

NAME = "org.freedesktop.portal.Settings"
XML = f"""<node><interface name="{NAME}">
<method name="Read"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<method name="ReadOne"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<signal name="SettingChanged"><arg type="s"/><arg type="s"/><arg type="v"/></signal>
<property name="version" type="u" access="read"/></interface></node>"""
SCHEME = ("org.freedesktop.appearance", "color-scheme")
PATH = "/org/freedesktop/portal/desktop"
values = {"dark": 1, "light": 2}
now = sys.argv[2]


def call(_bus, _sender, _path, _interface, method, args, reply):
    if args.unpack() != SCHEME:
        reply.return_dbus_error("org.freedesktop.portal.Error.NotFound", "not here")
        return
    value = GLib.Variant("u", values[now])
    # The old method wraps its answer twice.
    reply.return_value(GLib.Variant("(v)", (GLib.Variant("v", value) if method == "Read" else value,)))


def line(source, _condition):
    global now
    for word in os.read(source, 100).decode().split():
        now = word
        bus.emit_signal(None, PATH, NAME, "SettingChanged", GLib.Variant("(ssv)", (*SCHEME, GLib.Variant("u", values[now]))))
    return True


bus = Gio.bus_get_sync(Gio.BusType.SESSION)
bus.register_object(PATH, Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], call, lambda *_: GLib.Variant("u", 2), None)
Gio.bus_own_name_on_connection(bus, "org.freedesktop.portal.Desktop", 0, None, None)
GLib.io_add_watch(os.open(sys.argv[1], os.O_RDWR), GLib.IO_IN, line)
GLib.MainLoop().run()
