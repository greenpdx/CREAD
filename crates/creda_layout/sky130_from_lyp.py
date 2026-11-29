"""Writes src/sky130.rs from open_pdks' sky130/klayout/sky130.lyp:

    python3 -I sky130_from_lyp.py sky130.lyp src/sky130.rs

The .lyp is https://github.com/RTimothyEdwards/open_pdks (Apache-2.0),
sky130/klayout/sky130.lyp. Each layer and datatype once, the first named.
"""
import re
import sys
import xml.etree.ElementTree as E

rows, seen = [], set()


def dither(code):
    """A pattern's place in PATTERNS: `C<n>` is the custom pattern n (its
    order, less one); of KLayout's own, `I0` is solid, `I1` hollow, and
    the rest drawn as dots."""
    code = code or "I0"
    if code.startswith("C"):
        return int(code[1:])
    return {"I0": 1, "I1": 0}.get(code, 2)


def walk(node):
    for p in node.findall("properties"):
        found = re.match(r"\s*(\d+)/(\d+)", p.findtext("source") or "")
        if found:
            layer, datatype = int(found[1]), int(found[2])
            name = re.split(r" - | \d+/\d+@", p.findtext("name"))[0].strip()
            if (layer, datatype) not in seen:
                seen.add((layer, datatype))
                colour = lambda tag: "0x" + (p.findtext(tag) or "#808080")[1:].upper()
                rows.append((layer, datatype, name, colour("fill-color"), colour("frame-color"), dither(p.findtext("dither-pattern"))))
        walk(p)


root = E.parse(sys.argv[1]).getroot()
walk(root)
patterns = sorted(root.findall("custom-dither-pattern"), key=lambda p: int(p.findtext("order")))
assert [int(p.findtext("order")) for p in patterns] == list(range(1, len(patterns) + 1))
assert patterns[0].findtext("name") == "blank" and patterns[1].findtext("name") == "solid"
rows.sort(key=lambda row: (row[0], row[1]))
out = [
    "// sky130's GDS layers: each layer and datatype, its name as KLayout shows",
    "// it (`met1.drawing`), and its fill and frame colours. Generated from",
    "// open_pdks' `sky130/klayout/sky130.lyp` (Apache-2.0),",
    "// https://github.com/RTimothyEdwards/open_pdks, by `sky130_from_lyp.py`;",
    "// not edited by hand.",
    "",
    "/// A layer of sky130: GDS layer, datatype, name, fill and frame",
    "/// (0xRRGGBB), and its fill's pattern, a place in `PATTERNS`.",
    "pub const LAYERS: &[(u16, u16, &str, u32, u32, u8)] = &[",
]
out += [f'    ({l}, {d}, "{n}", {f}, {fr}, {t}),' for l, d, n, f, fr, t in rows]
out += ["];", "", "/// The fills' patterns, a row a line, `*` drawn: first blank, then solid.", "pub const PATTERNS: &[(&str, &[&str])] = &["]
for p in patterns:
    lines = ", ".join(f'"{line.text}"' for line in p.find("pattern").findall("line"))
    out.append(f'    ("{p.findtext("name")}", &[{lines}]),')
out.append("];")
open(sys.argv[2], "w").write("\n".join(out) + "\n")
