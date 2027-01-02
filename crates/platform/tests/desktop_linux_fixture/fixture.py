"""The window the Linux desktop tests use: GTK 3 through ctypes, so it needs only the GTK
library itself and no typelib or Python package.

Commands come on stdin, one per line; every answer and every click is a line on stdout.
"""

import ctypes as C
import os
import queue
import sys
import threading
import time

gtk = C.CDLL("libgtk-3.so.0")
gobject = C.CDLL("libgobject-2.0.so.0")
glib = C.CDLL("libglib-2.0.so.0")
atk = C.CDLL("libatk-1.0.so.0")

P = C.c_void_p
S = C.c_char_p
CALLBACK = C.CFUNCTYPE(None, P, P)
TICK = C.CFUNCTYPE(C.c_int, P)


def fn(lib, name, result, *args):
    f = getattr(lib, name)
    f.restype, f.argtypes = result, list(args)
    return f


connect = fn(gobject, "g_signal_connect_data", C.c_ulong, P, S, CALLBACK, P, P, C.c_int)
timeout_add = fn(glib, "g_timeout_add", C.c_uint, C.c_uint, TICK, P)
set_prgname = fn(glib, "g_set_prgname", None, S)
init = fn(gtk, "gtk_init", None, P, P)
main = fn(gtk, "gtk_main", None)
window_new = fn(gtk, "gtk_window_new", P, C.c_int)
set_title = fn(gtk, "gtk_window_set_title", None, P, S)
set_size = fn(gtk, "gtk_window_set_default_size", None, P, C.c_int, C.c_int)
box_new = fn(gtk, "gtk_box_new", P, C.c_int, C.c_int)
pack = fn(gtk, "gtk_box_pack_start", None, P, P, C.c_int, C.c_int, C.c_uint)
add = fn(gtk, "gtk_container_add", None, P, P)
button_new = fn(gtk, "gtk_button_new_with_label", P, S)
entry_new = fn(gtk, "gtk_entry_new", P)
entry_get = fn(gtk, "gtk_entry_get_text", S, P)
entry_set = fn(gtk, "gtk_entry_set_text", None, P, S)
set_visibility = fn(gtk, "gtk_entry_set_visibility", None, P, C.c_int)
check_new = fn(gtk, "gtk_check_button_new_with_label", P, S)
check_get = fn(gtk, "gtk_toggle_button_get_active", C.c_int, P)
check_set = fn(gtk, "gtk_toggle_button_set_active", None, P, C.c_int)
combo_new = fn(gtk, "gtk_combo_box_text_new", P)
combo_add = fn(gtk, "gtk_combo_box_text_append_text", None, P, S)
combo_set = fn(gtk, "gtk_combo_box_set_active", None, P, C.c_int)
list_new = fn(gtk, "gtk_list_box_new", P)
label_new = fn(gtk, "gtk_label_new", P, S)
scale_new = fn(
    gtk, "gtk_scale_new_with_range", P, C.c_int, C.c_double, C.c_double, C.c_double
)
scroll_new = fn(gtk, "gtk_scrolled_window_new", P, P, P)
scroll_v = fn(gtk, "gtk_scrolled_window_get_vadjustment", P, P)
adj_get = fn(gtk, "gtk_adjustment_get_value", C.c_double, P)
show_all = fn(gtk, "gtk_widget_show_all", None, P)
grab_focus = fn(gtk, "gtk_widget_grab_focus", None, P)
accessible = fn(gtk, "gtk_widget_get_accessible", P, P)
set_name = fn(atk, "atk_object_set_name", None, P, S)

TITLE = b"Noyce Desktop Fixture"
big = "--big" in sys.argv

set_prgname(b"desktop-fixture")
init(None, None)
window = window_new(0)
set_title(window, TITLE)
set_size(window, 460, 420)
box = box_new(1, 6)
add(window, box)


def say(text):
    sys.stdout.write(text + "\n")
    sys.stdout.flush()


def put(widget, name=None, grow=False):
    if name:
        set_name(accessible(widget), name)
    pack(box, widget, int(grow), int(grow), 0)
    return widget


clicks = 0


@CALLBACK
def clicked(_widget, _data):
    global clicks
    clicks += 1


@CALLBACK
def closed(_widget, _data):
    sys.exit(0)


save = put(button_new(b"Save"))
connect(save, b"clicked", clicked, None, None, 0)
connect(window, b"destroy", closed, None, None, 0)
proxy = put(entry_new(), b"Proxy address")
password = put(entry_new(), b"Password")
set_visibility(password, 0)
entry_set(password, b"hunter2")
check = put(check_new(b"Use a proxy server"))
mode = put(combo_new(), b"Mode")
combo_add(mode, b"Auto")
combo_add(mode, b"Manual")
combo_set(mode, 0)
volume = put(scale_new(0, 0.0, 100.0, 1.0), b"Volume")
places = list_new()
for place in (b"Home", b"Work"):
    add(places, label_new(place))
put(places, b"Places")
scroll = scroll_new(None, None)
rows = box_new(1, 0)
for i in range(3000 if big else 60):
    add(rows, label_new(b"Row %d" % i))
add(scroll, rows)
put(scroll, b"Log", grow=True)
show_all(window)

commands = queue.Queue()


def listen():
    for line in sys.stdin:
        commands.put(line.strip())
    commands.put("quit")


@TICK
def tick(_data):
    while True:
        try:
            word, _, rest = commands.get_nowait().partition(" ")
        except queue.Empty:
            return 1
        if word == "quit":
            sys.stdout.flush()
            os._exit(0)
        elif word == "check":
            check_set(check, int(rest))
        elif word == "focus":
            grab_focus({"proxy": proxy, "password": password, "save": save}[rest])
        elif word == "hang":
            time.sleep(float(rest))
        say(
            "state %d|%d|%d|%s|%s"
            % (
                clicks,
                check_get(check),
                int(adj_get(scroll_v(scroll))),
                entry_get(password).decode(),
                entry_get(proxy).decode(),
            )
        )


threading.Thread(target=listen, daemon=True).start()
timeout_add(10, tick, None)
say("ready")
main()
