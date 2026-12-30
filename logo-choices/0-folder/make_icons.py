"""Writes the colour icons to assets/icons/*.svg. Run it after changing a drawing.

Every icon sits on a 32 x 32 grid and is built from flat shapes with soft gradients,
so that all of them read as one family in the light and the dark theme.
"""

import pathlib

OUT = pathlib.Path(__file__).parent / "icons"

# name: (top colour, bottom colour)
TONES = {
    "blue": ("#4FB5F5", "#0F6CBD"),
    "deep": ("#2B88D8", "#0B4A8B"),
    "sky": ("#B9E3FF", "#6CC0F5"),
    "teal": ("#4FD6C4", "#0B8A84"),
    "green": ("#7ED957", "#1E9E45"),
    "leaf": ("#C7F2A4", "#7BD35A"),
    "gold": ("#FFD75E", "#F2A100"),
    "orange": ("#FFAB5C", "#E8590C"),
    "red": ("#FF8A80", "#D13438"),
    "pink": ("#FF9BD0", "#D6338A"),
    "violet": ("#B79CFF", "#6B45D6"),
    "grape": ("#8E6FF0", "#4A2BB0"),
    "slate": ("#8A99A8", "#55636F"),
    "steel": ("#C9D3DC", "#93A1AE"),
    "mist": ("#F4F8FB", "#D3DEE7"),
    "night": ("#4B5A68", "#2C3843"),
    # The folders of the program and its apps: the front, and the back that shows behind it.
    "power": ("#6A7BFF", "#3A22C9"),
    "power-back": ("#3B2CC4", "#24128F"),
    "bolt": ("#FFE46B", "#FFA800"),
    "check": ("#3F9BEA", "#0B4A8B"),
    "check-back": ("#1A5FA6", "#0A3A70"),
    "big": ("#FFAB5C", "#E8590C"),
    "big-back": ("#D9691C", "#A93D04"),
    "copies": ("#A5DB4B", "#4C9A12"),
    "copies-back": ("#5E9E1E", "#39700B"),
    "music": ("#FF9BD0", "#D6338A"),
    "music-back": ("#CB3F8B", "#97195C"),
    "video": ("#A283FF", "#5B32CC"),
    "video-back": ("#5F3BC4", "#3C1D93"),
    "downloads": ("#7ED957", "#1E9E45"),
    "downloads-back": ("#2E9A45", "#12692B"),
    "search": ("#6B7C8C", "#2C3843"),
    "search-back": ("#3C4955", "#1D262E"),
    "archives": ("#FFCB4D", "#E88A00"),
    "archives-back": ("#D98A0A", "#A65F00"),
    "viewer": ("#4FD6C4", "#0B8A84"),
    "viewer-back": ("#178F88", "#075F5B"),
    "island": ("#FF8A80", "#D13438"),
    "island-back": ("#C43C3F", "#8E1A1E"),
    "wallpaper": ("#6CC8FF", "#1B84DB"),
    "wallpaper-back": ("#2381CC", "#0E5594"),
}
# Lit from the corner, not from above.
ASLANT = {"power", "bolt"}


def g(tone):
    return f"url(#{tone})"


def rect(x, y, w, h, r, fill, extra=""):
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}" {extra}/>'


def circle(x, y, r, fill, extra=""):
    return f'<circle cx="{x}" cy="{y}" r="{r}" fill="{fill}" {extra}/>'


def path(d, fill="none", extra=""):
    return f'<path d="{d}" fill="{fill}" {extra}/>'


def line(d, color, width, extra=""):
    return f'<path d="{d}" fill="none" stroke="{color}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round" {extra}/>'


WHITE = "#FFFFFF"

ICONS = {
    "home": [
        path("M16 3.2 L28.6 14 a1.6 1.6 0 0 1 -1 2.8 H26 V26 a2.6 2.6 0 0 1 -2.6 2.6 H8.6 A2.6 2.6 0 0 1 6 26 V16.8 H4.4 a1.6 1.6 0 0 1 -1 -2.8 Z", g("orange")),
        path("M8 15.5 L16 8.6 L24 15.5 V25.2 a1.4 1.4 0 0 1 -1.4 1.4 H9.4 A1.4 1.4 0 0 1 8 25.2 Z", g("mist")),
        rect(13, 18, 6, 8.6, 1.2, g("blue")),
    ],
    "guide": [
        circle(7, 7, 4, g("green")),
        circle(25, 16, 4, g("blue")),
        circle(7, 25, 4, g("violet")),
        line("M11.5 7 H19 a4.5 4.5 0 0 1 0 9 H13 a4.5 4.5 0 0 0 0 9 H24", "#8A99A8", 2.4, 'stroke-dasharray="0.1 4.2"'),
        line("M5.3 7.1 L6.6 8.4 L8.9 5.8", WHITE, 1.5),
        circle(25, 16, 1.5, WHITE),
        circle(7, 25, 1.5, WHITE),
    ],
    "automatic": [
        path("M18.5 2.5 L6.4 17.3 a1.1 1.1 0 0 0 0.9 1.8 H13.6 L11.6 29 a0.7 0.7 0 0 0 1.2 0.6 L25.7 14.4 a1.1 1.1 0 0 0 -0.9 -1.8 H18.2 L19.8 3.1 a0.7 0.7 0 0 0 -1.3 -0.6 Z", g("gold")),
        path("M18.5 2.5 L6.4 17.3 a1.1 1.1 0 0 0 0.9 1.8 H13.6 L18.2 12.6 L19.8 3.1 a0.7 0.7 0 0 0 -1.3 -0.6 Z", g("orange"), 'opacity="0.45"'),
    ],
    "report": [
        path("M8.4 3 H19 L26 10 V26.4 A2.6 2.6 0 0 1 23.4 29 H8.4 A2.4 2.4 0 0 1 6 26.6 V5.4 A2.4 2.4 0 0 1 8.4 3 Z", g("blue")),
        path("M19 3 L26 10 H20.8 A1.8 1.8 0 0 1 19 8.2 Z", g("sky")),
        rect(10, 13, 12, 1.9, 0.95, WHITE, 'opacity="0.95"'),
        rect(10, 17, 8, 1.9, 0.95, WHITE, 'opacity="0.75"'),
        circle(22, 23.4, 6.2, g("green")),
        line("M19.2 23.6 L21.2 25.6 L25 21.5", WHITE, 1.9),
    ],
    "settings": [
        path("M14.1 2.8 h3.8 l0.8 3.5 a10 10 0 0 1 2.7 1.1 l3.1 -1.9 l2.7 2.7 l-1.9 3.1 a10 10 0 0 1 1.1 2.7 l3.5 0.8 v3.8 l-3.5 0.8 a10 10 0 0 1 -1.1 2.7 l1.9 3.1 l-2.7 2.7 l-3.1 -1.9 a10 10 0 0 1 -2.7 1.1 l-0.8 3.5 h-3.8 l-0.8 -3.5 a10 10 0 0 1 -2.7 -1.1 l-3.1 1.9 l-2.7 -2.7 l1.9 -3.1 a10 10 0 0 1 -1.1 -2.7 l-3.5 -0.8 v-3.8 l3.5 -0.8 a10 10 0 0 1 1.1 -2.7 l-1.9 -3.1 l2.7 -2.7 l3.1 1.9 a10 10 0 0 1 2.7 -1.1 Z", g("slate"), 'transform="translate(0 -0.7)"'),
        circle(16, 16, 5.4, g("mist")),
        circle(16, 16, 2.6, g("blue")),
    ],
    "specs": [
        rect(5, 5, 22, 16, 2.4, g("deep")),
        rect(6.8, 6.8, 18.4, 12.4, 1, g("sky")),
        path("M2.2 22.6 H29.8 L28.6 25.4 A2 2 0 0 1 26.8 26.6 H5.2 A2 2 0 0 1 3.4 25.4 Z", g("steel")),
        circle(16, 13, 4.6, g("blue")),
        rect(15.1, 12.4, 1.8, 3.4, 0.9, WHITE),
        circle(16, 10.7, 1.05, WHITE),
    ],
    "battery": [
        rect(3, 9, 23.5, 14, 3.4, g("night")),
        rect(27.2, 13, 2.6, 6, 1.3, g("slate")),
        rect(5.2, 11.2, 19.1, 9.6, 1.8, "#FFFFFF", 'opacity="0.16"'),
        rect(5.2, 11.2, 13.6, 9.6, 1.8, g("green")),
        path("M13.4 11.8 L9.6 16.5 H12 L11.2 20.3 L15.2 15.4 H12.7 Z", WHITE),
    ],
    "storage": [
        rect(4, 4.5, 24, 23, 3, g("slate")),
        rect(6.4, 7, 19.2, 10.4, 1.6, g("mist")),
        rect(8.6, 9.2, 8, 1.8, 0.9, g("blue")),
        rect(8.6, 12.6, 12, 1.6, 0.8, g("steel")),
        line("M7 22.4 H11 L12.8 19.8 L15.4 25 L17.2 22.4 H21", "#8DF06A", 1.7),
        circle(24.2, 22.4, 1.5, g("leaf")),
    ],
    "ownership": [
        path("M16 2.8 C19 5 22.6 6.2 26.2 6.4 A1.2 1.2 0 0 1 27.4 7.6 V15 C27.4 22 22.4 26.8 16.4 29.1 a1.1 1.1 0 0 1 -0.8 0 C9.6 26.8 4.6 22 4.6 15 V7.6 A1.2 1.2 0 0 1 5.8 6.4 C9.4 6.2 13 5 16 2.8 Z", g("blue")),
        path("M16 2.8 C19 5 22.6 6.2 26.2 6.4 A1.2 1.2 0 0 1 27.4 7.6 V15 C27.4 22 22.4 26.8 16 29.2 Z", g("deep"), 'opacity="0.55"'),
        path("M12.4 14 V12 a3.6 3.6 0 0 1 7.2 0 V14", "none", 'stroke="#FFFFFF" stroke-width="1.9"'),
        rect(10.6, 13.8, 10.8, 8.2, 1.8, g("gold")),
        circle(16, 17.4, 1.3, "#7A4B00"),
        rect(15.4, 17.8, 1.2, 2.4, 0.6, "#7A4B00"),
    ],
    "screen": [
        rect(12.5, 22, 7, 5, 0.5, g("steel")),
        rect(9, 26, 14, 2.4, 1.2, g("slate")),
        rect(2.8, 4, 26.4, 19, 2.8, g("night")),
        path("M4.8 7 A1.2 1.2 0 0 1 6 5.8 H12.4 V21.2 H6 A1.2 1.2 0 0 1 4.8 20 Z", g("red")),
        rect(12.2, 5.8, 7.6, 15.4, 0, g("green")),
        path("M19.6 5.8 H26 A1.2 1.2 0 0 1 27.2 7 V20 A1.2 1.2 0 0 1 26 21.2 H19.6 Z", g("blue")),
        path("M4.8 7 A1.2 1.2 0 0 1 6 5.8 H19 L9 21.2 H6 A1.2 1.2 0 0 1 4.8 20 Z", WHITE, 'opacity="0.18"'),
    ],
    "keyboard": [
        rect(2.2, 7, 27.6, 18, 3.2, g("violet")),
        *[rect(5 + i * 3.8, 10, 2.8, 2.8, 0.8, WHITE, 'opacity="0.95"') for i in range(6)],
        *[rect(5 + i * 3.8, 14.3, 2.8, 2.8, 0.8, WHITE, 'opacity="0.95"') for i in range(6)],
        rect(5, 18.7, 2.8, 2.8, 0.8, WHITE, 'opacity="0.95"'),
        rect(8.8, 18.7, 14.2, 2.8, 0.8, g("gold")),
        rect(24, 18.7, 2.8, 2.8, 0.8, WHITE, 'opacity="0.95"'),
    ],
    "touchpad": [
        rect(3, 5, 26, 22, 3.2, g("slate")),
        rect(5.2, 7.2, 21.6, 13, 1.6, g("mist")),
        rect(5.2, 21.4, 10.2, 3.6, 1.1, g("steel")),
        rect(16.6, 21.4, 10.2, 3.6, 1.1, g("steel")),
        line("M8.4 16.8 C11 10 14 18 17 12.6", "#4FB5F5", 1.8),
        path("M16.6 10.4 L24.4 13.6 L21 14.9 L19.6 18.2 Z", g("deep")),
    ],
    "touchscreen": [
        rect(3, 3.4, 22, 17, 2.6, g("teal")),
        rect(5, 5.4, 18, 13, 1.2, g("mist")),
        circle(15.6, 11.8, 4.6, g("teal"), 'opacity="0.35"'),
        path("M14 12 a1.9 1.9 0 0 1 3.8 0 V18 L24 19.4 a3 3 0 0 1 2.3 3.4 L25.6 27 A2.8 2.8 0 0 1 22.9 29.2 H17.4 A3 3 0 0 1 15 28 L10.6 22.2 a1.6 1.6 0 0 1 2.2 -2.2 L14 21 Z", g("gold")),
    ],
    "speakers": [
        path("M4.4 11.4 H9.4 L16.2 5.6 a1.1 1.1 0 0 1 1.8 0.9 V25.5 a1.1 1.1 0 0 1 -1.8 0.9 L9.4 20.6 H4.4 A1.9 1.9 0 0 1 2.5 18.7 V13.3 A1.9 1.9 0 0 1 4.4 11.4 Z", g("blue")),
        path("M9.4 11.4 L16.2 5.6 a1.1 1.1 0 0 1 1.8 0.9 V25.5 a1.1 1.1 0 0 1 -1.8 0.9 L9.4 20.6 Z", g("deep")),
        line("M21.4 12 a5.6 5.6 0 0 1 0 8", "#F2A100", 2.3),
        line("M24.6 8.4 a10.6 10.6 0 0 1 0 15.2", "#E8590C", 2.3),
    ],
    "microphone": [
        rect(11, 2.8, 10, 17, 5, g("pink")),
        rect(13, 6.6, 6, 1.4, 0.7, WHITE, 'opacity="0.75"'),
        rect(13, 9.8, 6, 1.4, 0.7, WHITE, 'opacity="0.75"'),
        rect(13, 13, 6, 1.4, 0.7, WHITE, 'opacity="0.75"'),
        line("M7 14.6 a9 9 0 0 0 18 0", "#6F7F8E", 2.3),
        line("M16 23.8 V28 M11.4 28.4 H20.6", "#6F7F8E", 2.3),
    ],
    "camera": [
        path("M11.4 5.8 H20.6 L22.8 9 H26.4 A2.8 2.8 0 0 1 29.2 11.8 V23.4 A2.8 2.8 0 0 1 26.4 26.2 H5.6 A2.8 2.8 0 0 1 2.8 23.4 V11.8 A2.8 2.8 0 0 1 5.6 9 H9.2 Z", g("slate")),
        circle(16, 17, 7.2, g("mist")),
        circle(16, 17, 5.4, g("deep")),
        circle(16, 17, 3, g("blue")),
        circle(14.4, 15.4, 1.3, WHITE, 'opacity="0.9"'),
        circle(25.2, 12.8, 1.3, g("red")),
    ],
    "ports": [
        rect(11.2, 3, 9.6, 8, 1.4, g("steel")),
        rect(13.2, 5.4, 2, 2.6, 0.5, "#55636F"),
        rect(16.8, 5.4, 2, 2.6, 0.5, "#55636F"),
        path("M9.4 10.4 H22.6 A1.6 1.6 0 0 1 24.2 12 V18 A6 6 0 0 1 18.2 24 H13.8 A6 6 0 0 1 7.8 18 V12 A1.6 1.6 0 0 1 9.4 10.4 Z", g("teal")),
        line("M16 24.4 V29", "#55636F", 3),
        line("M16 20.6 V13.8 M13.2 16 V17 L16 19 M18.8 14.8 V16 L16 18", WHITE, 1.3),
        circle(16, 13.6, 1.1, WHITE),
    ],
    "wireless": [
        line("M3.6 12.2 a17.6 17.6 0 0 1 24.8 0", "#0F6CBD", 3.2),
        line("M8 16.9 a11.4 11.4 0 0 1 16 0", "#2B95E0", 3.2),
        line("M12.2 21.4 a5.4 5.4 0 0 1 7.6 0", "#58BCF6", 3.2),
        circle(16, 26, 2.3, g("gold")),
    ],
    "body": [
        path("M6.4 4 H21.6 A2 2 0 0 1 23.6 6 V17.6 H4.4 V6 A2 2 0 0 1 6.4 4 Z", g("slate")),
        rect(6.4, 6, 15.2, 10, 0.8, g("sky")),
        path("M2.4 18.8 H25.6 L24.4 21.8 A2 2 0 0 1 22.6 23 H5.4 A2 2 0 0 1 3.6 21.8 Z", g("steel")),
        circle(20.6, 19, 6.6, g("gold")),
        circle(20.6, 19, 4.6, g("mist")),
        line("M25.6 24 L29 27.6", "#E8590C", 3.4),
        line("M18.4 18 a2.6 2.6 0 0 1 2.2 -1.6", "#4FB5F5", 1.4),
    ],
    "processor": [
        *[rect(9 + i * 4.6, 2.4, 2, 27.2, 1, g("gold")) for i in range(4)],
        *[rect(2.4, 9 + i * 4.6, 27.2, 2, 1, g("gold")) for i in range(4)],
        rect(6, 6, 20, 20, 3, g("night")),
        rect(10.4, 10.4, 11.2, 11.2, 1.8, g("blue")),
        path("M10.4 12.2 A1.8 1.8 0 0 1 12.2 10.4 H21.6 L10.4 21.6 Z", WHITE, 'opacity="0.25"'),
    ],
    "graphics": [
        rect(2.4, 5, 2.4, 22, 1.1, g("steel")),
        rect(4.8, 7.6, 24.8, 14.6, 2.6, g("grape")),
        rect(8, 22.2, 12, 3, 0.8, g("gold")),
        circle(12, 14.9, 5, "#FFFFFF", 'opacity="0.22"'),
        circle(22.8, 14.9, 5, "#FFFFFF", 'opacity="0.22"'),
        *[
            path("M0 0 C1.4 -1.6 3.4 -1.8 4 -0.4 C3 0.8 1.4 0.8 0 0 Z", WHITE, f'transform="translate({x} 14.9) rotate({a})"')
            for x in (12, 22.8)
            for a in (0, 72, 144, 216, 288)
        ],
        circle(12, 14.9, 1.2, g("pink")),
        circle(22.8, 14.9, 1.2, g("pink")),
    ],
    "memory": [
        path("M3.4 8 H28.6 A1.4 1.4 0 0 1 30 9.4 V13 a1.8 1.8 0 0 0 0 3.6 V22.4 H2 V16.6 a1.8 1.8 0 0 0 0 -3.6 V9.4 A1.4 1.4 0 0 1 3.4 8 Z", g("green")),
        *[rect(5.4 + i * 5.6, 10.6, 4, 7, 0.9, g("night")) for i in range(4)],
        *[rect(3.6 + i * 3.2, 22, 2, 3.4, 0.5, g("gold")) for i in range(8) if i != 4],
    ],
    "drivespeed": [
        path("M16 5 A13 13 0 0 0 4.7 24.4 a2 2 0 0 0 1.8 1.1 H25.5 a2 2 0 0 0 1.8 -1.1 A13 13 0 0 0 16 5 Z", g("night")),
        line("M7.6 20.6 A9 9 0 0 1 10.4 11", "#7BD35A", 2.6),
        line("M13 9.5 A9 9 0 0 1 19 9.5", "#FFD75E", 2.6),
        line("M21.6 11 A9 9 0 0 1 24.4 20.6", "#FF7A70", 2.6),
        path("M22 12.2 L17.9 20.3 A2.3 2.3 0 1 1 14.4 17.6 Z", WHITE),
        circle(16, 19, 1, "#D13438"),
    ],
}

# The picture on the start page.
LAPTOP = [
    '<defs><linearGradient id="sky2" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#7CC9FF"/><stop offset="0.5" stop-color="#2E7FE0"/><stop offset="1" stop-color="#5B3FD0"/></linearGradient></defs>',
    '<ellipse cx="80" cy="97" rx="72" ry="4.5" fill="#000000" opacity="0.10"/>',
    rect(24, 6, 112, 76, 6, g("night")),
    rect(28.5, 10.5, 103, 67, 2.5, "url(#sky2)"),
    path("M28.5 62 C50 40 64 66 86 48 C104 34 118 44 131.5 34 V75 A2.5 2.5 0 0 1 129 77.5 H31 A2.5 2.5 0 0 1 28.5 75 Z", "#FFFFFF", 'opacity="0.18"'),
    path("M28.5 72 C54 56 78 76 100 60 C114 50 124 54 131.5 50 V75 A2.5 2.5 0 0 1 129 77.5 H31 A2.5 2.5 0 0 1 28.5 75 Z", "#FFFFFF", 'opacity="0.22"'),
    circle(80, 8.4, 0.9, "#8A99A8"),
    path("M10 84 H150 L146 92.5 A5 5 0 0 1 141.5 95.4 H18.5 A5 5 0 0 1 14 92.5 Z", g("steel")),
    path("M66 84 H94 L92.6 86.4 A2 2 0 0 1 91 87.2 H69 A2 2 0 0 1 67.4 86.4 Z", g("slate")),
    circle(124, 70, 15, "#FFFFFF"),
    circle(124, 70, 13, g("green")),
    line("M117.8 70.4 L122.4 75 L130.6 65.8", WHITE, 3),
]

# Two pages, one behind the other, and a magnifier: files that are there twice.
ICONS["files"] = [
    path("M6.4 3 H15.4 L20.6 8.2 V21.6 A1.8 1.8 0 0 1 18.8 23.4 H6.4 A1.8 1.8 0 0 1 4.6 21.6 V4.8 A1.8 1.8 0 0 1 6.4 3 Z", g("steel")),
    path("M12.4 7.4 H21.4 L26.6 12.6 V26.4 A1.8 1.8 0 0 1 24.8 28.2 H12.4 A1.8 1.8 0 0 1 10.6 26.4 V9.2 A1.8 1.8 0 0 1 12.4 7.4 Z", g("blue")),
    path("M21.4 7.4 L26.6 12.6 H23 A1.6 1.6 0 0 1 21.4 11 Z", g("sky")),
    rect(13.6, 15, 9.6, 1.7, 0.85, WHITE, 'opacity="0.9"'),
    rect(13.6, 18.4, 6.4, 1.7, 0.85, WHITE, 'opacity="0.7"'),
    line("M26.2 26.4 L29.4 29.6", "#4A2BB0", 2.6),
    circle(23.4, 23.6, 4.4, g("gold")),
    circle(23.4, 23.6, 2.6, g("mist")),
]

# The mark of Power Explorer: a folder, whose front steps up beside its tab. The program and each of its apps have it, every one in a
# colour of its own and with its sign on the front, so that they are known as one family wherever Windows shows them. After changing one:
#     cargo test draw_the_icons_of_windows -- --ignored
def folder(tone):
    return [
        path("M4.8 3.6 H11.6 A3.4 3.4 0 0 1 14 4.6 L16.4 7 H26.6 A4.4 4.4 0 0 1 31 11.4 V22 H1 V7.4 A3.8 3.8 0 0 1 4.8 3.6 Z", g(f"{tone}-back")),
        path("M1 14.4 A2.4 2.4 0 0 1 3.4 12 H12.6 A3 3 0 0 0 14.8 11 L16 9.8 A3 3 0 0 1 18.2 8.8 H26.6 A4.4 4.4 0 0 1 31 13.2 V24 A4.8 4.8 0 0 1 26.2 28.8 H5.8 A4.8 4.8 0 0 1 1 24 Z", g(tone)),
    ]


# With a bolt: the program itself.
ICONS["logo"] = folder("power") + [
    path("M18.9 10.9 L9.9 20.6 A0.7 0.7 0 0 0 10.4 21.8 H14.7 L12.9 27.4 A0.6 0.6 0 0 0 13.9 28 L22.7 18.3 A0.7 0.7 0 0 0 22.2 17.1 H17.9 L19.9 11.5 A0.6 0.6 0 0 0 18.9 10.9 Z", g("bolt")),
]

# A screen with a play button and a bar of how far it has played.
ICONS["player"] = [
    rect(2.6, 5, 26.8, 22, 3.6, g("grape")),
    circle(16, 14.6, 6.6, g("pink")),
    path("M14 11.4 L19.4 14.6 L14 17.8 Z", WHITE),
    rect(6.4, 22.6, 19.2, 1.8, 0.9, WHITE, 'opacity="0.3"'),
    rect(6.4, 22.6, 11.4, 1.8, 0.9, WHITE),
    circle(17.8, 23.5, 1.9, WHITE),
]

# The apps. The players, the archives and the Viewer have theirs also in Windows, as in "Open with" and on the files they open.
# A list: the files.
ICONS["app-files"] = folder("power") + [
    rect(8.4, 14.6, 15.2, 2.6, 1.3, WHITE),
    rect(8.4, 18.9, 15.2, 2.6, 1.3, WHITE, 'opacity="0.8"'),
    rect(8.4, 23.2, 9.6, 2.6, 1.3, WHITE, 'opacity="0.6"'),
]
# A tick: the laptop check.
ICONS["app-check"] = folder("check") + [line("M10 20.2 L14.4 24.4 L22.4 15.4", WHITE, 3.4)]
# Bars of growing size: the biggest files.
ICONS["app-big"] = folder("big") + [
    rect(8.6, 20.2, 3.8, 5.2, 1.2, WHITE),
    rect(14.1, 16.8, 3.8, 8.6, 1.2, WHITE),
    rect(19.6, 12.8, 3.8, 12.6, 1.2, WHITE),
]
# Two that are the same: the repeated files.
ICONS["app-copies"] = folder("copies") + [
    rect(9.2, 13.4, 9, 9, 2, WHITE, 'opacity="0.55"'),
    rect(13.8, 16.6, 9.2, 9.2, 2, WHITE),
]
# Two joined notes: the music player.
ICONS["app-music"] = folder("music") + [
    line("M13.4 23 V14.6 L21.4 12.8 V21.2", WHITE, 2.3),
    '<ellipse cx="11.4" cy="23.2" rx="3" ry="2.5" fill="#FFFFFF"/>',
    '<ellipse cx="19.4" cy="21.4" rx="3" ry="2.5" fill="#FFFFFF"/>',
]
# The sign to play: the video player.
ICONS["app-video"] = folder("video") + [
    path("M12.6 14.6 L21.4 19.4 L12.6 24.2 Z", WHITE, 'stroke="#FFFFFF" stroke-width="2.4" stroke-linejoin="round"'),
]
# An arrow down to a line: the downloads.
ICONS["app-downloads"] = folder("downloads") + [line("M16 12.8 V20.6 M12 17.2 L16 21.2 L20 17.2 M10 25.2 H22", WHITE, 2.7)]
# A magnifying glass: the search.
ICONS["app-search"] = folder("search") + [
    circle(14.8, 18, 4.9, "none", 'stroke="#FFFFFF" stroke-width="2.7"'),
    line("M18.6 21.8 L22 25.2", WHITE, 3.1),
]
# A zip: the archives.
ICONS["app-archives"] = folder("archives") + [
    rect(14.2, 11.4, 3.6, 2.5, 0.6, WHITE),
    rect(14.2, 15.2, 3.6, 2.5, 0.6, WHITE),
    path("M12.6 19 H19.4 V24.2 A1.9 1.9 0 0 1 17.5 26.1 H14.5 A1.9 1.9 0 0 1 12.6 24.2 Z M14.8 22 H17.2 V24 H14.8 Z", WHITE, 'fill-rule="evenodd"'),
]
# An eye: the Viewer.
ICONS["app-viewer"] = folder("viewer") + [
    path("M6.6 19.4 C10.6 12.8 21.4 12.8 25.4 19.4 C21.4 26 10.6 26 6.6 19.4 Z", WHITE),
    circle(16, 19.4, 3.4, g("viewer-back")),
    circle(17.2, 18.2, 1, WHITE),
]
# The pill at the top of a screen, with a cover and the beats of a song: the Island.
ICONS["app-island"] = folder("island") + [
    rect(7, 15, 18, 8.8, 4.4, WHITE),
    circle(11.4, 19.4, 2.1, g("island-back")),
    rect(16, 18.4, 1.9, 3, 0.95, g("island-back")),
    rect(18.8, 17, 1.9, 4.8, 0.95, g("island-back")),
]
# Hills and the sun: the wallpapers.
ICONS["app-wallpaper"] = folder("wallpaper") + [
    circle(21.6, 14.4, 2.2, WHITE),
    path("M7 24.6 L12.6 16.8 L16.4 21.4 L18.8 18.8 L25 24.6 Z", WHITE, 'stroke="#FFFFFF" stroke-width="1.6" stroke-linejoin="round"'),
]

ICONS["language"] = [
    circle(16, 16, 13, g("blue")),
    path("M16 3 C9.5 9 9.5 23 16 29 C22.5 23 22.5 9 16 3 Z M16 3 V29 M4.2 11.5 H27.8 M4.2 20.5 H27.8",
         "none", 'stroke="#FFFFFF" stroke-width="1.7" stroke-opacity="0.92"'),
]


def svg(parts, width=32, height=32):
    used = [t for t in TONES if any(f"url(#{t})" in p for p in parts)]
    defs = "".join(
        f'<linearGradient id="{t}" x1="0" y1="0" x2="{int(t in ASLANT)}" y2="1">'
        f'<stop offset="0" stop-color="{TONES[t][0]}"/><stop offset="1" stop-color="{TONES[t][1]}"/></linearGradient>'
        for t in used
    )
    body = "\n".join(parts)
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}">\n'
        f"<defs>{defs}</defs>\n{body}\n</svg>\n"
    )


OUT.mkdir(exist_ok=True)
for name, parts in ICONS.items():
    (OUT / f"{name}.svg").write_text(svg(parts), encoding="utf-8")
(OUT / "laptop.svg").write_text(svg(LAPTOP, 160, 104), encoding="utf-8")
print(len(ICONS) + 1, "icons")
