import collections, json, pathlib, re, subprocess, sys

here = pathlib.Path(__file__).resolve().parent
targets = ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
used, packages = set(), {}
for t in targets:
    m = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", t], cwd=here.parent, capture_output=True, check=True).stdout)
    packages |= {p["id"]: p for p in m["packages"]}
    nodes = {n["id"]: n for n in m["resolve"]["nodes"]}
    todo = [i for i in m["workspace_members"] if packages[i]["name"] in ("lk-ui", "lk-setup")]
    seen = set()
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    used |= seen

NAMES = re.compile(r"(?i)^(licen[sc]e|copying|notice|copyright|unlicense|ofl)")
texts, without = collections.defaultdict(set), []
listed = []
for p in sorted((packages[i] for i in used), key=lambda p: (p["name"], p["version"])):
    if p["name"].startswith("lk-"):
        continue
    who = f"{p['name']} {p['version']}"
    folder = pathlib.Path(p["manifest_path"]).parent
    listed.append(f"{who} — {p['license'] or 'ver su texto'} — {p['repository'] or ''}".rstrip(" —"))
    files = [f for f in folder.iterdir() if f.is_file() and NAMES.match(f.name)]
    files += [f for f in folder.rglob("*") if f.is_file() and NAMES.match(f.name) and f.parent != folder and "test" not in str(f.parent)]
    for f in files:
        text = f.read_text("utf8", "replace").replace("\r\n", "\n").strip()
        texts[re.sub(r"[ \t]+\n", "\n", text)].add(who)
    if not files:
        without.append((who, p["license"], ", ".join(p["authors"])))

line = "=" * 100
out = ["LinkTok incluye estas bibliotecas, cada una con su licencia. / LinkTok includes these libraries, each under its own license.", "", *listed]
if without:
    out += ["", "Estas no traen el texto en su paquete; valen los textos de más abajo que corresponden a la licencia que declaran:", ""]
    out += [f"{w} — {l} — {a}".rstrip(" —") for w, l, a in without]
for text, who in sorted(texts.items(), key=lambda t: sorted(t[1])):
    out += ["", line, ", ".join(sorted(who)), line, "", text]
result = "\n".join(out) + "\n"
if re.search(r"(?i)[a-z]:[\\/]users[\\/]|/home/", result):
    sys.exit("hay una carpeta personal en las licencias")
(here / "licencias" / "Terceros.txt").write_text(result, "utf8", newline="\n")
print(f"{len(listed)} bibliotecas, {len(texts)} textos, {len(without)} sin texto propio, {len(result) // 1024} KB")
for w in without:
    print("  sin texto:", *w[:2])
