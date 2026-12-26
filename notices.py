"""Regenerates THIRD-PARTY-NOTICES.txt from the crates that ship in the Windows build.
Usage: python notices.py <pdfium folder>"""
import json, pathlib, subprocess, sys

meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-gnu"], capture_output=True, check=True).stdout)
pkgs = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
seen, todo = set(), [meta["resolve"]["root"]]
while todo:
    i = todo.pop()
    if i in seen: continue
    seen.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
out = ["Quire PDF includes the open-source components below. Each is used under its own licence.\n"]
texts = {}
for i in sorted(seen - {meta["resolve"]["root"]}, key=lambda i: pkgs[i]["name"]):
    p = pkgs[i]
    out.append(f"{p['name']} {p['version']}  ({p['license'] or 'see licence text'})  {p.get('repository') or ''}")
    for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT")):
            t = f.read_text("utf8", "replace").strip()
            texts.setdefault("".join(t.lower().split()), (t, []))[1].append(p["name"])  # same text, different line breaks
def section(title, body): out.append("\n" + "=" * 90 + f"\n{title}\n" + "=" * 90 + f"\n{body}\n")
section("Lucide icons", pathlib.Path("assets/lucide-LICENSE.txt").read_text("utf8"))
pdf = pathlib.Path(sys.argv[1])
section("PDFium", (pdf / "LICENSE").read_text("utf8", "replace"))
for f in sorted((pdf / "licenses").iterdir()): section(f"PDFium component: {f.stem}", f.read_text("utf8", "replace"))
for t, names in texts.values(): section(", ".join(sorted(set(names))), t)
pathlib.Path("THIRD-PARTY-NOTICES.txt").write_text("\n".join(out), "utf8")
lic = sorted({pkgs[i]["license"] or "?" for i in seen})
print(len(seen) - 1, "crates;", "\n".join(lic))
