#!/usr/bin/python3 -I
"""A mouse and a keyboard for the headless desktop, plugged in for as long as the script runs.

hand.py reads lines (or ';'-separated words) from its argument or standard input:
  move X Y [STEPS]   fast X Y   down|up [left|right|middle]   click X Y [BUTTON [TIMES]]   wheel N
  key ctrl+shift+s   hold ctrl   let ctrl   type some text
  wait SECONDS   shot NAME   sh COMMAND"""
import os, socket, struct, subprocess, sys, tempfile, time

W, H = (int(v) for v in os.environ.get("SCREEN", "1600x1000").split("x"))
s = socket.socket(socket.AF_UNIX)
s.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))


def send(obj, op, *args, fd=None):
    body = b""
    for a in args:
        if isinstance(a, str):
            t = a.encode() + b"\0"
            body += struct.pack("=I", len(t)) + t + b"\0" * (-len(t) % 4)
        else:
            body += struct.pack("=i" if a < 0 else "=I", a)
    msg = struct.pack("=IHH", obj, op, 8 + len(body)) + body
    if fd is None:
        s.sendall(msg)
    else:
        socket.send_fds(s, [msg], [fd])


send(1, 1, 2)  # wl_display.get_registry -> 2
send(1, 0, 3)  # wl_display.sync -> 3
names, buf = {}, b""
while True:
    buf += s.recv(65536)
    done = False
    while len(buf) >= 8:
        obj, op, size = struct.unpack("=IHH", buf[:8])
        if len(buf) < size:
            break
        body, buf = buf[8:size], buf[size:]
        if obj == 2 and op == 0:
            name, n = struct.unpack("=II", body[:8])
            names[body[8:8 + n - 1].decode()] = name
        done |= obj == 3
    if done:
        break
bind = lambda what, version, new: send(2, 0, names[what], what, version, new)
bind("zwlr_virtual_pointer_manager_v1", 1, 4)
send(4, 0, 0, 5)  # create_virtual_pointer -> 5
bind("wl_seat", 1, 6)
bind("zwp_virtual_keyboard_manager_v1", 1, 7)
send(7, 0, 6, 8)  # create_virtual_keyboard -> 8
# KEYBOARD='us(intl)' is one with dead keys.
KEYMAP = b"""xkb_keymap { xkb_keycodes { include "evdev+aliases(qwerty)" }; xkb_types { include "complete" };
xkb_compat { include "complete" }; xkb_symbols { include "pc+KEYBOARD+inet(evdev)" }; };\0""".replace(b"KEYBOARD", os.environ.get("KEYBOARD", "us").encode())
with tempfile.TemporaryFile() as f:
    f.write(KEYMAP)
    f.flush()
    send(8, 0, 1, len(KEYMAP), fd=f.fileno())

CODES = {c: i for start, row in ((2, "1234567890-="), (16, "qwertyuiop[]"), (30, "asdfghjkl;'`"), (44, "zxcvbnm,./")) for i, c in enumerate(row, start)}
CODES["\\"] = 43
CODES |= dict(escape=1, backspace=14, tab=15, enter=28, space=57, up=103, left=105, right=106, down=108, pageup=104, pagedown=109, home=102, end=107, delete=111,
              f1=59, f2=60, f3=61, f4=62, f5=63, f6=64, f7=65, f8=66, f10=68, plus=13, kpplus=78, kpminus=74)
MODS = dict(shift=(42, 1), ctrl=(29, 4), alt=(56, 8), super=(125, 64))
SHIFTED = dict(zip('!@#$%^&*()_+{}:"<>?', "1234567890-=[];',./"))
t0, at, held = time.time(), [W / 2, H / 2], []
BUTTON = {"left": 272, "right": 273, "middle": 274}
now = lambda: int((time.time() - t0) * 1000)


def move(x, y):
    at[:] = [x, y]
    send(5, 1, now(), int(x), int(y), W, H)
    send(5, 4)


def button(name, down):
    send(5, 2, now(), BUTTON[name], int(down))
    send(5, 4)


def mod(name, down):
    (held.append if down else held.remove)(name)
    send(8, 1, now(), MODS[name][0], int(down))
    send(8, 2, sum(MODS[m][1] for m in set(held)), 0, 0, 0)


def press(combo):
    *mods, k = combo.split("+") if len(combo) > 1 else [combo]
    for m in mods:
        mod(m, True)
    for down in (1, 0):
        send(8, 1, now(), CODES[k], down)
        time.sleep(0.02)
    for m in reversed(mods):
        mod(m, False)


def run(one):
    w = one.split()
    if not w or w[0].startswith("#"):
        return
    if w[0] == "fast":
        move(float(w[1]), float(w[2]))
        return time.sleep(0.001)
    if w[0] == "move":
        x, y, n = float(w[1]), float(w[2]), int(w[3]) if len(w) > 3 else 1
        x0, y0 = at
        for i in range(1, n + 1):
            move(x0 + (x - x0) * i / n, y0 + (y - y0) * i / n)
            time.sleep(0.008)
    elif w[0] in ("down", "up"):
        button(w[1] if len(w) > 1 else "left", w[0] == "down")
    elif w[0] == "click":
        move(float(w[1]), float(w[2]))
        time.sleep(0.04)
        for _ in range(int(w[4]) if len(w) > 4 else 1):
            for down in (True, False):
                button(w[3] if len(w) > 3 else "left", down)
                time.sleep(0.03)
    elif w[0] == "wheel":
        send(5, 5, 0)  # from a wheel
        n = int(w[1])
        send(5, 7, now(), 0, int(n * 15 * 256), n)
        send(5, 4)
    elif w[0] == "key":
        for k in w[1:]:
            press(k)
            time.sleep(0.03)
    elif w[0] in ("hold", "let"):
        mod(w[1], w[0] == "hold")
    elif w[0] == "type":
        for c in one.strip()[5:]:
            c = {" ": "space"}.get(c, c)
            press("shift+" + c.lower() if c.isupper() else "shift+" + SHIFTED[c] if c in SHIFTED else c)
    elif w[0] == "wait":
        time.sleep(float(w[1]))
    elif w[0] == "shot":
        time.sleep(0.25)
        subprocess.run(["grim", f"/out/{w[1]}.png"], check=True)
    elif w[0] == "sh":
        subprocess.run(one.strip()[3:], shell=True)
    else:
        sys.exit(f"hand.py: {one}")
    time.sleep(0.03)


time.sleep(0.2)
for line in (sys.argv[1].replace(";", "\n") if len(sys.argv) > 1 else sys.stdin.read()).split("\n"):
    run(line)
time.sleep(0.2)
