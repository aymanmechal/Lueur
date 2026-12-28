# SPDX-License-Identifier: GPL-3.0-or-later
"""Faux serveur OpenRGB pour essayer Lueur sans toucher aux vraies LED.

  python scripts/faux_openrgb.py [port]        (16742 par defaut)

Il annonce deux bandes Robobloq (255 et 100 LED pour 54 vraies), une manette et un clavier avec sa matrice. Chaque
seconde, il ecrit une ligne JSON : images recues et derniere couleur de quelques LED de chaque appareil.
"""
import json, socket, struct, sys, threading, time

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 16742
text = lambda s: struct.pack("<H", len(s) + 1) + s.encode() + b"\0"


def mode(name, value, flags, bright=(0, 0, 0)):
    return text(name) + struct.pack("<iI10I", value, flags, 0, 0, bright[0], bright[1], 0, 0, 0, bright[2], 0, 1) + struct.pack("<H", 0)


def device(kind, name, vendor, serial, leds, matrix=None):
    modes = [mode("Static", 1, 80, (1, 255, 40)), mode("Direct", 2, 48, (1, 255, 40)), mode("Off", 3, 0)]
    zone = text("Zone") + struct.pack("<iIII", 2 if matrix else 1, leds, leds, leds)
    if matrix:
        cells = [0xFFFFFFFF if v is None else v for row in matrix for v in row]
        zone += struct.pack("<HII", 8 + 4 * len(cells), len(matrix), len(matrix[0])) + struct.pack(f"<{len(cells)}I", *cells)
    else:
        zone += struct.pack("<H", 0)
    zone += struct.pack("<H", 0)
    d = struct.pack("<i", kind) + b"".join(map(text, (name, vendor, "faux", "1.0", serial, "hid")))
    d += struct.pack("<Hi", len(modes), 0) + b"".join(modes) + struct.pack("<H", 1) + zone
    d += struct.pack("<H", leds) + b"".join(text(f"LED {i}") + struct.pack("<I", i) for i in range(leds))
    d += struct.pack("<H", leds) + bytes(4 * leds)
    return struct.pack("<I", len(d) + 4) + d


KEYS = [[r * 15 + c if (r, c) != (4, 5) else None for c in range(15)] for r in range(5)]
DEVICES = [
    ("interieure", 255, device(4, "Robobloq Monitor Light Strip", "Robobloq", "aaa", 255)),
    ("manette", 1, device(10, "Sony DualShock 4", "Sony", "", 1)),
    ("exterieure", 100, device(4, "Robobloq Monitor Light Strip", "Robobloq", "bbb", 100)),
    ("clavier", 75, device(5, "Clavier Test", "Test", "k1", 75, KEYS)),
]
stats = [{"images": 0, "couleurs": None, "mode": None, "luminosite": None} for _ in DEVICES]


def client(c):
    def recv(n):
        b = b""
        while len(b) < n:
            p = c.recv(n - len(b))
            if not p: raise ConnectionError
            b += p
        return b
    reply = lambda dev, pkt, data: c.sendall(b"ORGB" + struct.pack("<III", dev, pkt, len(data)) + data)
    try:
        while True:
            magic, dev, pkt, size = struct.unpack("<4sIII", recv(16))
            assert magic == b"ORGB", magic
            data = recv(size)
            if pkt == 40: reply(0, 40, struct.pack("<I", 5))
            elif pkt == 0: reply(0, 0, struct.pack("<I", len(DEVICES)))
            elif pkt == 1: reply(dev, 1, DEVICES[dev][2])
            elif pkt == 1050:
                total, n = struct.unpack("<IH", data[:6])
                assert total == size == 6 + 4 * n and n == DEVICES[dev][1], (total, size, n)
                stats[dev]["images"] += 1
                stats[dev]["couleurs"] = [data[6 + 4 * i:9 + 4 * i].hex() for i in range(n)]
            elif pkt in (1101, 1102):
                total, index, ln = struct.unpack("<IIH", data[:10])
                assert total == size
                stats[dev]["mode"] = data[10:9 + ln].decode()
                stats[dev]["luminosite"] = struct.unpack("<I", data[10 + ln + 36:10 + ln + 40])[0]
    except (ConnectionError, OSError):
        pass


def report():
    while True:
        time.sleep(1)
        out = {}
        for (name, _, _), s in zip(DEVICES, stats):
            c = s["couleurs"]
            out[name] = {"i/s": s["images"], "mode": s["mode"], "lum": s["luminosite"], "leds": c and [c[0], c[min(26, len(c) - 1)], c[min(53, len(c) - 1)], c[-1]]}
            s["images"] = 0
        print(json.dumps(out), flush=True)


threading.Thread(target=report, daemon=True).start()
srv = socket.create_server(("127.0.0.1", PORT))
while True:
    threading.Thread(target=client, args=(srv.accept()[0],), daemon=True).start()
