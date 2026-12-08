#!/usr/bin/env python3
"""Regenerates the boot splash's generated parts: the dot images and the data
block of dotshell/dotshell.script (between "# BEGIN GENERATED" and
"# END GENERATED"). Run from this directory after changing a design here:

    python3 gen.py

snowflake.json is nixos-icons' nix-snowflake.png sampled onto a hex grid, 32
dots across: [x, y, tone, lambda] with x, y in logo widths from the centre.
"""
import json
import math
import random
import re

from PIL import Image, ImageDraw

SIZE = 400                  # the snowflake's width on screen, px
SPACING = SIZE / 32

# Catppuccin Mocha. The order is the colour index used in the script.
COLORS = [
    ("blue", (137, 180, 250)), ("lavender", (180, 190, 254)), ("mauve", (203, 166, 247)),
    ("sapphire", (116, 199, 236)), ("green", (166, 227, 161)), ("peach", (250, 179, 135)),
    ("red", (243, 139, 168)), ("teal", (148, 226, 213)), ("pink", (245, 194, 231)),
    ("yellow", (249, 226, 175)), ("text", (205, 214, 244)), ("maroon", (235, 160, 172)),
    ("sky", (137, 220, 235)), ("flamingo", (242, 205, 205)), ("overlay", (108, 112, 134)),
]
CI = {n: i for i, (n, _) in enumerate(COLORS)}


def dot_png(path, color, d, r):
    s = 4
    im = Image.new("RGBA", (d * s, d * s), (0, 0, 0, 0))
    c = d * s / 2
    ImageDraw.Draw(im).ellipse([c - r * s, c - r * s, c + r * s, c + r * s], fill=color + (255,))
    im.resize((d, d), Image.LANCZOS).save(path)


# Pixel-art decorations in dots. Each: rows, a colour per letter, the grid
# step (px), and where the art's centre goes relative to the logo's centre.
ART = {
    "hat": dict(step=9, at=(-80, -205), colors={"R": "red", "W": "text"}, rows=[
        "..........WW",
        "........RRWW",
        "......RRRR..",
        ".....RRRRR..",
        "....RRRRRR..",
        "...RRRRRRR..",
        "..RRRRRRRR..",
        ".WWWWWWWWWW.",
        ".WWWWWWWWWW.",
    ]),
    "pumpkin": dict(step=10, at=(0, 0), colors={"O": "peach", "G": "green"}, rows=[
        ".....GG....",
        "....GG.....",
        "..OOOOOOO..",
        ".OOOOOOOOO.",
        "OO..OOO..OO",
        "OOO.OOO.OOO",
        "OOOOO.OOOOO",
        "OO.......OO",
        "OOO.O.O.OOO",
        ".OOOOOOOOO.",
        "..OOOOOOO..",
    ]),
    "heart": dict(step=11, at=(0, 2), colors={"R": "red", "P": "pink"}, rows=[
        ".RR...RR.",
        "RPRR.RRRR",
        "RPRRRRRRR",
        "RRRRRRRRR",
        ".RRRRRRR.",
        "..RRRRR..",
        "...RRR...",
        "....R....",
    ]),
    "moon": dict(step=10, at=(4, 0), colors={"Y": "yellow"}, rows=[
        "...YYYY..",
        ".YYYY....",
        "YYYY.....",
        "YYY......",
        "YYY......",
        "YYYY.....",
        ".YYYY....",
        "...YYYY..",
    ]),
    "ghost": dict(step=10, at=(0, 0), colors={"W": "text", "E": "overlay"}, rows=[
        "...WWWWW...",
        "..WWWWWWW..",
        ".WWWWWWWWW.",
        ".WW.WWW.WW.",
        ".WW.WWW.WW.",
        ".WWWWWWWWW.",
        ".WWWW.WWWW.",
        ".WWWWWWWWW.",
        ".WW.WWW.WW.",
        ".W...W...W.",
    ]),
    "sun": dict(step=10, at=(0, 0), colors={"Y": "yellow", "P": "peach"}, rows=[
        "....P....",
        ".P..Y..P.",
        "...YYY...",
        "..YYYYY..",
        "PYYYYYYYP",
        "..YYYYY..",
        "...YYY...",
        ".P..Y..P.",
        "....P....",
    ]),
    # Game nods: their materials and objects, not their characters.
    "pickaxe": dict(step=10, at=(0, 0), colors={"S": "sapphire", "H": "peach"}, rows=[
        "....SSSS...",
        "......SSS..",
        ".....H..SS.",
        "....H....S.",
        "...H.......",
        "..H........",
        ".H.........",
        "H..........",
    ]),
    "sword": dict(step=10, at=(0, -4), colors={"B": "text", "G": "yellow", "H": "peach"}, rows=[
        "....B....",
        "...BBB...",
        "...BBB...",
        "...BBB...",
        "...BBB...",
        "...BBB...",
        ".GGGGGGG.",
        "....H....",
        "....H....",
        "...GGG...",
    ]),
    "coin": dict(step=11, at=(0, 0), colors={"Y": "yellow", "P": "peach"}, rows=[
        "...YYY...",
        "..YYYYY..",
        ".YYYPYYY.",
        ".YYYPYYY.",
        ".YYYPYYY.",
        ".YYYPYYY.",
        "..YYYYY..",
        "...YYY...",
    ]),
    "sprout": dict(step=10, at=(0, 0), colors={"G": "green", "P": "flamingo"}, rows=[
        "..G...G..",
        "...G.G...",
        ".GG.G.GG.",
        "...GGG...",
        "....P....",
        "...PPP...",
        "...PPP...",
        "....P....",
        "....P....",
    ]),
}
PORTAL = [".XXX.", "X...X", "X...X", "X...X", "X...X", "X...X", "X...X", "X...X", ".XXX."]
FLOWER = ["..P..", ".PPP.", "PPYPP", ".PPP.", "..P.."]


def art_dots(name):
    a = ART[name]
    rows = a["rows"]
    h, w = len(rows), max(len(r) for r in rows)
    out = []
    for r, row in enumerate(rows):
        for c, ch in enumerate(row):
            if ch != ".":
                x = a["at"][0] + (c - (w - 1) / 2) * a["step"]
                y = a["at"][1] + (r - (h - 1) / 2) * a["step"]
                out.append((x, y, CI[a["colors"][ch]]))
    return out


def main():
    flake = json.load(open("snowflake.json"))
    for name, rgb in COLORS:
        dot_png(f"dotshell/flake-{name}.png", rgb, 12, 4.3)
        dot_png(f"dotshell/spark-{name}.png", rgb, 8, 2.2)
        sq = Image.new("RGBA", (12, 12), (0, 0, 0, 0))
        ImageDraw.Draw(sq).rectangle([1, 1, 10, 10], fill=rgb + (255,))
        sq.save(f"dotshell/block-{name}.png")

    rnd = random.Random(7)
    L = ["# BEGIN GENERATED (gen.py: don't edit by hand)"]
    L.append("# Colour index -> dot images (big for the logo and art, small for sparks).")
    for i, (name, _) in enumerate(COLORS):
        L.append(f'big[{i}] = Image("flake-{name}.png"); spark[{i}] = Image("spark-{name}.png"); blk[{i}] = Image("block-{name}.png");')
    L.append(f"COLORS = {len(COLORS)};")
    L.append("# The snowflake: offset from the logo centre (px), tone (0 darker lambdas,")
    L.append("# 1 lighter), lambda (0-5), distance from the centre in dot steps, angle")
    L.append("# (radians), and a random phase for twinkling.")
    for i, (x, y, t, l) in enumerate(flake):
        px, py = x * SIZE, y * SIZE
        L.append(
            f"fx[{i}] = {px:.1f}; fy[{i}] = {py:.1f}; ft[{i}] = {t}; fl[{i}] = {l}; "
            f"fd[{i}] = {math.hypot(px, py) / SPACING:.2f}; fa[{i}] = {math.atan2(py, px):.3f}; "
            f"fp[{i}] = {rnd.uniform(0, 6.283):.2f};"
        )
    L.append(f"count = {len(flake)};")
    tips = []
    for k in range(6):
        v = [p for p in flake if p[3] == k]
        f = max(v, key=lambda p: math.hypot(p[0], p[1]))
        tips.append((f[0] * SIZE, f[1] * SIZE))
    decos = list(ART) + ["flowers", "portals"]
    L.append("# Decorations: deco_n[k] dots from deco_start[k]: x/y offsets, colour index.")
    base = 0
    most = 0
    for k, name in enumerate(decos):
        if name == "flowers":
            dots = []
            petals = ["pink", "mauve", "peach", "flamingo", "lavender", "red"]
            for j, (tx, ty) in enumerate(tips):
                # just outside the tip
                d = math.hypot(tx, ty)
                ox, oy = tx + tx / d * 20, ty + ty / d * 20
                for r, row in enumerate(FLOWER):
                    for c, ch in enumerate(row):
                        if ch != ".":
                            col = "yellow" if ch == "Y" else petals[j]
                            dots.append((ox + (c - 2) * 7, oy + (r - 2) * 7, CI[col]))
        elif name == "portals":
            dots = []
            for side, col in [(-1, "sapphire"), (1, "peach")]:
                for r, row in enumerate(PORTAL):
                    for c, ch in enumerate(row):
                        if ch != ".":
                            dots.append((side * 255 + (c - 2) * 10, (r - 4) * 10, CI[col]))
        else:
            dots = art_dots(name)
        L.append(f"# {k}: {name}")
        L.append(f"deco_start[{k}] = {base}; deco_n[{k}] = {len(dots)};")
        for j, (x, y, c) in enumerate(dots):
            L.append(f"dx[{base + j}] = {x:.1f}; dy[{base + j}] = {y:.1f}; dc[{base + j}] = {c};")
        base += len(dots)
        most = max(most, len(dots))
    L.append(f"DECOS = {len(decos)}; DECO_MOST = {most};")
    for k, name in enumerate(decos):
        L.append(f"DECO_{name.upper()} = {k};")
    for name, _ in COLORS:
        L.append(f"C_{name.upper()} = {CI[name]};")
    L.append("# END GENERATED")
    block = "\n".join(L)

    path = "dotshell/dotshell.script"
    s = open(path).read()
    s = re.sub(r"# BEGIN GENERATED.*?# END GENERATED", lambda _: block, s, flags=re.S)
    open(path, "w").write(s)
    print(f"{len(flake)} logo dots, {len(decos)} decorations, {len(COLORS)} colours")


if __name__ == "__main__":
    main()
