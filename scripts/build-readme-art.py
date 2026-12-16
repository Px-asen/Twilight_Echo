#!/usr/bin/env python3
"""Builds the README artwork in assets/readme/ as plain SVG.

Everything is printed the way the Nova pages print it: the "TwilightEcho Nova" wordmark and the
dots mark are ports of crates/twilight-pages/src/local_pages/echo_wordmark.rs and echo_kit.rs
(dots_mark, spot), set on the same hexagonal screen. No fonts are involved, so the banner looks
the same on every machine.

    python scripts/build-readme-art.py
"""

from __future__ import annotations

import math
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "assets" / "readme"
TAU = math.tau
PI = math.pi

# ---------------------------------------------------------------- wordmark (echo_wordmark.rs)

HW = 0.11
X = 0.72
TOP = -0.1
BOTTOM = 1.4
PITCH = 0.1
WORDS = [("TwilightEcho", False), ("Nova", True)]
WORD_GAP = 0.45


def line(a, b):
    return ("line", a, b)


def arc(c, r, a0, a1):
    return ("arc", c, r, a0, a1)


def shifted(s, dx):
    if s[0] == "line":
        _, a, b = s
        return ("line", (a[0] + dx, a[1]), (b[0] + dx, b[1]))
    _, c, r, a0, a1 = s
    return ("arc", (c[0] + dx, c[1]), r, a0, a1)


def distance(s, p):
    if s[0] == "line":
        _, a, b = s
        vx, vy = b[0] - a[0], b[1] - a[1]
        t = ((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / max(vx * vx + vy * vy, 1e-6)
        t = min(max(t, 0.0), 1.0)
        return math.hypot(p[0] - a[0] - vx * t, p[1] - a[1] - vy * t)
    _, c, r, a0, a1 = s
    dx, dy = p[0] - c[0], p[1] - c[1]
    t = math.atan2(dy, dx)
    while t < a0:
        t += TAU
    while t >= a0 + TAU:
        t -= TAU
    if t <= a1:
        return abs(math.hypot(dx, dy) - r)

    def end(a):
        return math.hypot(p[0] - c[0] - r * math.cos(a), p[1] - c[1] - r * math.sin(a))

    return min(end(a0), end(a1))


def letter(ch):
    top, base, mid = HW, 1 - HW, 1 - X + HW
    bx, by, br = X / 2, 1 - X / 2, X / 2 - HW
    bowl = arc((bx, by), br, 0, TAU)
    edge = X - HW
    table = {
        "T": (0.74, [line((HW, top), (0.74 - HW, top)), line((0.37, top), (0.37, base))]),
        "w": (1.1, [line((HW, mid), (0.33, base)), line((0.33, base), (0.55, mid)), line((0.55, mid), (0.77, base)), line((0.77, base), (1.1 - HW, mid))]),
        "i": (2 * HW, [line((HW, mid), (HW, base)), line((HW, 0.05), (HW, 0.05))]),
        "l": (2 * HW, [line((HW, top), (HW, base))]),
        "g": (X, [bowl, line((edge, mid), (edge, 1.06)), arc((edge - 0.2, 1.06), 0.2, 0, 0.75 * PI)]),
        "h": (X, [line((HW, top), (HW, base)), arc((bx, by), br, PI, TAU), line((edge, by), (edge, base))]),
        "t": (0.5, [line((0.25, 0.16), (0.25, base)), line((HW, mid), (0.5 - HW, mid))]),
        "E": (0.62, [line((HW, top), (HW, base)), line((HW, top), (0.62 - HW, top)), line((HW, 0.5), (0.56 - HW, 0.5)), line((HW, base), (0.62 - HW, base))]),
        "c": (0.66, [arc((bx, by), br, 0.25 * PI, 1.75 * PI)]),
        "o": (X, [bowl]),
        "N": (0.8, [line((HW, top), (HW, base)), line((0.8 - HW, top), (0.8 - HW, base)), line((HW, top), (0.8 - HW, base))]),
        "v": (0.68, [line((HW, mid), (0.34, base)), line((0.34, base), (0.68 - HW, mid))]),
        "a": (X, [bowl, line((edge, mid), (edge, base))]),
    }
    return table.get(ch, (0.3, []))


def spacing(a, b):
    return {
        ("T", "w"): -0.04,
        ("o", "v"): 0.07,
        ("v", "a"): 0.07,
        ("E", "c"): 0.1,
        ("h", "o"): 0.1,
        ("t", "E"): 0.14,
    }.get((a, b), 0.12)


def layout():
    glyphs, x = [], 0.0
    for n, (word, accent) in enumerate(WORDS):
        if n:
            x += WORD_GAP
        prev = None
        for ch in word:
            if prev:
                x += spacing(prev, ch)
            w, strokes = letter(ch)
            glyphs.append({"x": x, "w": w, "accent": accent, "strokes": [shifted(s, x) for s in strokes]})
            x += w
            prev = ch
    return glyphs, x


def coverage(glyphs, p):
    best = (float("inf"), False)
    for g in glyphs:
        if not (g["x"] - 0.3 < p[0] < g["x"] + g["w"] + 0.3):
            continue
        for s in g["strokes"]:
            d = distance(s, p)
            if d < best[0]:
                best = (d, g["accent"])
    return min(max(0.5 - (best[0] - HW) / (PITCH * 0.9), 0.0), 1.0), best[1]


def wordmark_dots(cap):
    """Dots of "TwilightEcho Nova" at `cap` px cap height: (x, y, r, accent), plus (w, h)."""
    glyphs, width = layout()
    crest = next((g["x"] - WORD_GAP / 2 for g in glyphs if g["accent"]), width)
    p = PITCH * cap
    q = cap / round(1 / (PITCH * 0.866))
    w, h = width * cap, (BOTTOM - TOP) * cap
    rows, cols = math.ceil(h / q), math.ceil(w / p) + 1
    dots = []
    for j in range(rows):
        y = (j + 0.5) * q
        shift = 0.5 if j % 2 else 0.0
        for i in range(cols):
            x = (i + 0.25 + shift) * p
            u = (x / cap, y / cap + TOP)
            c, accent = coverage(glyphs, u)
            if c <= 0:
                continue
            if u[0] < crest:
                swell = 0.68 + 0.32 * u[0] / crest
            else:
                swell = 1 - 0.3 * min(max((u[0] - crest) / (width - crest), 0.0), 1.0)
            r = p * 0.5 * 0.92 * math.sqrt(c * swell)
            if r >= 0.4:
                dots.append((x, y, r, accent))
    return dots, (w, h)


# ---------------------------------------------------------------- marks (echo_kit.rs)


def dots_mark(side):
    p = side / 4
    out = []
    for row in range(3):
        for col in range(4):
            x = p * (col + 0.5 + (0.5 if row == 1 else 0.0))
            y = side / 2 + (row - 1) * p * 0.866
            r = p * 0.5 * math.sqrt(max(1 - x / side, 0.0))
            if r >= 0.5:
                out.append((x, y, r))
    return out


# ---------------------------------------------------------------- svg helpers


def f(v):
    return f"{v:.2f}".rstrip("0").rstrip(".")


def circles(dots, fill, opacity=None):
    op = f' fill-opacity="{f(opacity)}"' if opacity is not None else ""
    body = "".join(f'<circle cx="{f(x)}" cy="{f(y)}" r="{f(r)}"/>' for x, y, r in dots)
    return f'<g fill="{fill}"{op}>{body}</g>'


THEMES = {
    "dark": {
        "card": "#271C26",
        "ink": "#E9DFEA",
        "accent": "#F07AB4",
        "marks": ("#F07AB4", "#B095F5", "#7FA8F5", "#F07AB4"),
    },
    "light": {
        "card": "#ECE9F6",
        "ink": "#2B2840",
        "accent": "#7A5CCB",
        "marks": ("#7A5CCB", "#3E5FA8", "#E58AB8", "#7A5CCB"),
    },
}

W, H = 1280, 400


def marker_path(kind, x, y, s):
    """The four section marks Nova sets before a heading: dot, dome, wedge, ring."""
    r = s / 2
    cx, cy = x + r, y + r
    if kind == "dot":
        return f'<circle cx="{f(cx)}" cy="{f(cy)}" r="{f(r)}"/>'
    if kind == "dome":
        return f'<path d="M{f(x)} {f(cy + r * 0.35)}A{f(r)} {f(r)} 0 0 1 {f(x + s)} {f(cy + r * 0.35)}Z"/>'
    if kind == "wedge":
        return f'<path d="M{f(x)} {f(y + s)}V{f(y)}A{f(s)} {f(s)} 0 0 1 {f(x + s)} {f(y + s)}Z"/>'
    sw = s * 0.2
    return f'<circle cx="{f(cx)}" cy="{f(cy)}" r="{f(r - sw / 2)}" fill="none" stroke="currentColor" stroke-width="{f(sw)}"/>'


def banner(theme):
    """The wordmark across the card, with the dots mark above it and the four marks below."""
    t = THEMES[theme]
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-label="TwilightEcho Nova">',
        f'<rect width="{W}" height="{H}" rx="40" fill="{t["card"]}"/>',
    ]

    left = 84
    glyphs, width = layout()
    cap = (W - 2 * left) / width
    dots, (_, wh) = wordmark_dots(cap)

    # Stack: dots mark, wordmark (cap top at 0.1 cap, descenders to 1.5 cap), marks.
    mark_side, mark_s = 56, 14
    gap_mark, gap_marks = 6, 14
    stack = mark_side + gap_mark + wh + gap_marks + mark_s
    top = (H - stack) / 2

    mark = [(left + x, top + y, r) for x, y, r in dots_mark(mark_side)]
    parts.append(circles(mark, t["accent"]))

    oy = top + mark_side + gap_mark
    parts.append(circles([(left + x, oy + y, r) for x, y, r, a in dots if not a], t["ink"]))
    parts.append(circles([(left + x, oy + y, r) for x, y, r, a in dots if a], t["accent"]))

    # The four marks Nova uses on its stat rows.
    my = oy + wh + gap_marks
    for idx, kind in enumerate(("dot", "dome", "wedge", "ring")):
        color = t["marks"][idx]
        parts.append(f'<g fill="{color}" color="{color}">{marker_path(kind, left + idx * 30, my, mark_s)}</g>')

    parts.append("</svg>")
    return "".join(parts)


MARK_COLORS = {"dot": "#E0609E", "dome": "#8B6FD6", "wedge": "#4C83D9", "ring": "#E0609E"}


def mark_svg(kind):
    color = MARK_COLORS[kind]
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="{color}" color="{color}">'
        f"{marker_path(kind, 3, 3, 18)}</svg>"
    )


# ---------------------------------------------------------------- date matrix (echo_hero.rs)

DIGITS = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
    [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
]


def matrix(number, q, x0=0.0, y0=0.0):
    """The discover page's date matrix: 5x7 digits a blank column apart, every cell a dot.
    Returns (lit, unlit, width) with dots as (x, y, r)."""
    lit, unlit = [], []
    cols = len(number) * 6 - 1
    for col in range(cols):
        d, c = divmod(col, 6)
        for row in range(7):
            x, y = x0 + (col + 0.5) * q, y0 + (row + 0.5) * q
            on = c < 5 and DIGITS[int(number[d])][row] >> (4 - c) & 1
            if on:
                lit.append((x, y, 0.42 * q))
            else:
                unlit.append((x, y, 0.13 * q))
    return lit, unlit, cols * q


NUMBER_COLORS = ["#E0609E", "#8B6FD6", "#4C83D9", "#E0609E", "#8B6FD6"]


def number_svg(n):
    """Chapter numbers for the README headings, lit in a colour that reads on both GitHub themes."""
    q = 10
    lit, unlit, w = matrix(f"{n:02d}", q)
    h = 7 * q
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {f(w)} {h}" width="{f(w * 0.4)}" height="{f(h * 0.4)}" role="img" aria-label="{n:02d}">'
        + circles(unlit, "#8B949E", 0.45)
        + circles(lit, NUMBER_COLORS[(n - 1) % len(NUMBER_COLORS)])
        + "</svg>"
    )


# ---------------------------------------------------------------- stat row (home_echo.rs)

FONT = "'Segoe UI', 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei', 'Noto Sans CJK SC', 'Noto Sans SC', system-ui, sans-serif"
STATS = {
    "zh": [("dot", "界面风格", "2", "套"), ("dome", "封面取色", "3", "色"), ("wedge", "参量均衡", "32", "段"), ("ring", "网络源协议", "4", "种")],
    "en": [("dot", "Interfaces", "2", "styles"), ("dome", "Cover palette", "3", "hues"), ("wedge", "Parametric EQ", "32", "bands"), ("ring", "Network sources", "4", "protocols")],
}
INK = {
    "light": {"ink": "#2B2840", "mute": "#6E6A86", "rule": "#2B2840"},
    "dark": {"ink": "#E9DFEA", "mute": "#A99DAA", "rule": "#E9DFEA"},
}


def stats_svg(lang, theme):
    """The home page's stat row, with the numbers set in the date matrix instead of type."""
    t, ink = THEMES[theme], INK[theme]
    w, h, col = 880, 124, 220
    q = 8.2
    parts = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-label="'
             + " · ".join(f"{label} {num}{unit if lang == 'zh' else ' ' + unit}" for _, label, num, unit in STATS[lang]) + '">']
    for i, (kind, label, num, unit) in enumerate(STATS[lang]):
        x0 = i * col + (6 if i == 0 else 30)
        if i:
            parts.append(f'<rect x="{i * col}" y="16" width="1" height="{h - 32}" fill="{ink["rule"]}" fill-opacity=".16"/>')
        color = t["marks"][i]
        parts.append(f'<g fill="{color}" color="{color}">{marker_path(kind, x0, 15, 13)}</g>')
        parts.append(f'<text x="{f(x0 + 21)}" y="26.5" font-family="{FONT}" font-size="15" fill="{ink["mute"]}">{label}</text>')
        lit, unlit, nw = matrix(num, q, x0 - q * 0.1, 48)
        parts.append(circles(unlit, ink["ink"], 0.13))
        parts.append(circles(lit, ink["ink"]))
        parts.append(f'<text x="{f(x0 + nw + 9)}" y="{f(48 + 7 * q - 4)}" font-family="{FONT}" font-size="16" fill="{ink["mute"]}">{unit}</text>')
    parts.append("</svg>")
    return "".join(parts)


# ---------------------------------------------------------------- sign-off (home_echo.rs footer)


def footer_svg(theme):
    """The dots mark over the wordmark, the way the home page signs off."""
    t = THEMES[theme]
    mute = INK[theme]["mute"]
    s = 1.6
    cap, mark, gap = 20 * s, 22 * s, 4 * s
    dots, (ww, wh) = wordmark_dots(cap)
    w, h = ww + 4, mark + gap + wh
    mx = (w - mark) / 2
    body = circles([(mx + x, y, r) for x, y, r in dots_mark(mark)], t["accent"])
    oy = mark + gap
    body += circles([(2 + x, oy + y, r) for x, y, r, a in dots if not a], mute)
    body += circles([(2 + x, oy + y, r) for x, y, r, a in dots if a], t["accent"])
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {f(w)} {f(h)}" width="{f(w)}" height="{f(h)}" role="img" aria-label="TwilightEcho Nova">'
        f"{body}</svg>"
    )


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for theme in THEMES:
        (OUT / f"banner-{theme}.svg").write_text(banner(theme), encoding="utf-8")
        (OUT / f"footer-{theme}.svg").write_text(footer_svg(theme), encoding="utf-8")
        for lang in STATS:
            (OUT / f"stats-{lang}-{theme}.svg").write_text(stats_svg(lang, theme), encoding="utf-8")
    for kind in MARK_COLORS:
        (OUT / f"mark-{kind}.svg").write_text(mark_svg(kind), encoding="utf-8")
    for n in range(1, 6):
        (OUT / f"no-{n:02d}.svg").write_text(number_svg(n), encoding="utf-8")
    for p in sorted(OUT.glob("*.svg")):
        print(f"{p.relative_to(OUT.parent.parent)}  {p.stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
