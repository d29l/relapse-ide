#!/usr/bin/env python3
"""Types and scrolls in the hidden test session (never the real one).

  drive.py <fifo in> <fifo out>   one JSON list of steps per line in, "ok" out after each
                       steps: key:ctrl+enter  type:text  click:x,y  rclick:x,y  mclick:x,y
                       drag:x,y>x,y  move:x,y
                       scroll:pixels[xTimes[@ms]]  wait:ms

A small Wayland client for zwp_virtual_keyboard_v1 and zwlr_virtual_pointer_v1.
"""
import array, json, os, socket, struct, subprocess, sys, tempfile, time

if "/rih." not in os.environ.get("XDG_RUNTIME_DIR", ""):
    sys.exit("drive.py only runs inside dev/hidden.sh")

SIZE = (1560, 1051)
sock = socket.socket(socket.AF_UNIX)
sock.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))
next_id = 2


def new_id():
    global next_id
    next_id += 1
    return next_id - 1


def text(value):
    raw = value.encode() + b"\0"
    return struct.pack("<I", len(raw)) + raw + b"\0" * (-len(raw) % 4)


def send(obj, opcode, body=b"", fd=None):
    message = struct.pack("<II", obj, (8 + len(body)) << 16 | opcode) + body
    extra = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))] if fd is not None else []
    sock.sendmsg([message], extra)


def roundtrip():
    done, buffer, seen = new_id(), b"", []
    send(1, 0, struct.pack("<I", done))
    while True:
        buffer += sock.recv(65536)
        while len(buffer) >= 8:
            obj, head = struct.unpack_from("<II", buffer)
            if len(buffer) < head >> 16:
                break
            body, buffer = buffer[8 : head >> 16], buffer[head >> 16 :]
            if obj == 1 and head & 0xFFFF == 0:
                sys.exit(f"wayland error: {body!r}")
            if obj == done:
                return seen
            seen.append((obj, head & 0xFFFF, body))


registry = new_id()
send(1, 1, struct.pack("<I", registry))
found = {}
for obj, opcode, body in roundtrip():
    if obj == registry and opcode == 0:
        name, length = struct.unpack_from("<II", body)
        found[body[8 : 8 + length - 1].decode()] = name


def bind(interface):
    obj = new_id()
    send(registry, 0, struct.pack("<I", found[interface]) + text(interface) + struct.pack("<II", 1, obj))
    return obj


seat = bind("wl_seat")
keyboards, pointers = bind("zwp_virtual_keyboard_manager_v1"), bind("zwlr_virtual_pointer_manager_v1")
keyboard, pointer = new_id(), new_id()
send(keyboards, 0, struct.pack("<II", seat, keyboard))
send(pointers, 0, struct.pack("<II", seat, pointer))
keymap = subprocess.run(["xkbcli", "compile-keymap", "--layout", "us"], capture_output=True, check=True).stdout + b"\0"
with tempfile.TemporaryFile(dir=os.environ["XDG_RUNTIME_DIR"]) as file:
    file.write(keymap)
    file.flush()
    send(keyboard, 0, struct.pack("<II", 1, len(keymap)), file.fileno())
    roundtrip()

KEYS = {"escape": 1, "backspace": 14, "tab": 15, "enter": 28, "space": 57, "home": 102, "up": 103, "pageup": 104,
        "left": 105, "right": 106, "end": 107, "down": 108, "pagedown": 109, "delete": 111, "f1": 59, "f5": 63}
for row, start in (("1234567890-=", 2), ("qwertyuiop[]", 16), ("asdfghjkl;'`", 30), ("\\zxcvbnm,./", 43)):
    KEYS |= {char: start + index for index, char in enumerate(row)}
KEYS[" "], KEYS["\n"] = 57, 28
SHIFTED = dict(zip('!@#$%^&*()_+{}:"~|<>?', "1234567890-=[];'`\\,./"))
MODS = {"shift": 1, "ctrl": 4, "alt": 8}
clock = lambda: int(time.monotonic() * 1000) & 0xFFFFFFFF


def press(key, mods=0):
    send(keyboard, 2, struct.pack("<IIII", mods, 0, 0, 0))
    for state in (1, 0):
        send(keyboard, 1, struct.pack("<III", clock(), KEYS[key], state))
    send(keyboard, 2, struct.pack("<IIII", 0, 0, 0, 0))


def move(where):
    x, y = map(int, where.split(","))
    send(pointer, 1, struct.pack("<IIIII", clock(), x, y, *SIZE))
    send(pointer, 4)


def button(kind, state):
    code = {"click": 0x110, "rclick": 0x111, "mclick": 0x112}[kind]
    send(pointer, 2, struct.pack("<III", clock(), code, state))
    send(pointer, 4)


def do(steps):
    for step in steps:
        kind, _, value = step.partition(":")
        if kind == "wait":
            time.sleep(int(value) / 1000)
        elif kind == "key":
            *mods, key = value.split("+")
            press(key, sum(MODS[mod] for mod in mods))
        elif kind == "type":
            for char in value:
                key = SHIFTED.get(char, char.lower())
                press(key, 1 if char in SHIFTED or char.isupper() else 0)
                time.sleep(0.03)
        elif kind == "move":
            move(value)
        elif kind in ("click", "rclick", "mclick"):
            move(value)
            for state in (1, 0):
                button(kind, state)
        elif kind == "drag":
            start, end = ([int(n) for n in where.split(",")] for where in value.split(">"))
            move(value.split(">")[0])
            button("click", 1)
            for part in range(1, 11):
                move(",".join(str(a + (b - a) * part // 10) for a, b in zip(start, end)))
                roundtrip()
                time.sleep(0.02)
            button("click", 0)
        elif kind == "scroll":
            value, _, gap = value.partition("@")
            amount, _, times = value.partition("x")
            for _ in range(int(times or 1)):
                send(pointer, 5, struct.pack("<I", 1))  # finger: exact pixels
                send(pointer, 3, struct.pack("<IIi", clock(), 0, int(float(amount) * 256)))
                send(pointer, 4)
                time.sleep(int(gap or 8) / 1000)
        else:
            sys.exit(f"unknown step {step}")
        roundtrip()


# One keyboard for the whole session: apps get upset by one that comes and goes.
with open(sys.argv[1]) as orders, open(sys.argv[2], "w") as replies:
    for order in orders:
        do(json.loads(order))
        time.sleep(0.15)
        print("ok", file=replies, flush=True)
