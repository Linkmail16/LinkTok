import pathlib, re, struct, sys

MACHINE = {"windows-x64": 0x8664, "windows-x64-v3": 0x8664, "windows-x86": 0x14C, "windows-arm64": 0xAA64, "Instalador": 0x14C}
WIN7 = set((pathlib.Path(__file__).parent / "windows7.txt").read_text(encoding="utf8").split("\n"))


def imports(b):
    """`dll!función` de la tabla de importación"""
    pe = struct.unpack_from("<I", b, 0x3C)[0]
    n, opt = struct.unpack_from("<H", b, pe + 6)[0], struct.unpack_from("<H", b, pe + 20)[0]
    wide = struct.unpack_from("<H", b, pe + 24)[0] == 0x20B
    sections = [struct.unpack_from("<IIII", b, pe + 24 + opt + 40 * i + 8) for i in range(n)]

    def at(rva):
        return next(rva - v + raw for size, v, rs, raw in sections if v <= rva < v + max(size, rs))

    def text(rva):
        o = at(rva)
        return b[o : b.index(b"\0", o)].decode()

    d = at(struct.unpack_from("<I", b, pe + 24 + (112 if wide else 96) + 8)[0])
    out = []
    while any(e := struct.unpack_from("<5I", b, d)):
        dll, t = text(e[3]).lower(), at(e[0] or e[4])
        step, fmt, by_number = (8, "<Q", 1 << 63) if wide else (4, "<I", 1 << 31)
        while v := struct.unpack_from(fmt, b, t)[0]:
            out.append(f"{dll}!{'#' + str(v & 0xFFFF) if v & by_number else text(v + 2)}")
            t += step
        d += 20
    return out


bad = []
for f in sorted(pathlib.Path(sys.argv[1]).iterdir()):
    b = f.read_bytes()
    say = lambda what: bad.append(f"{f.name}: {what}")
    if b"LK_PRUEBAS_" in b or b"ea4a6c63e29c520abef5507b132ec5f9" in b:
        say("está compilado con la característica `pruebas`")
    if n := len(re.findall(rb"(?i)[a-z]:[\\/]users[\\/][^\\/\0]|/home/[a-z0-9._-]+/", b)):
        say(f"lleva {n} rutas con el nombre del usuario que lo compiló")
    if f.suffix == ".exe":
        asked = imports(b)
        if dll := {m.split("!")[0] for m in asked if re.match(r"(?i)vcruntime|msvcp|api-ms-win-crt|libcurl|libgcc|libstdc", m)}:
            say(f"pide {sorted(dll)}")
        if "Instalador" in f.name and (new := sorted(set(asked) - WIN7)):
            say(f"mira si esto existe en Windows 7 y, si sí, añádelo a tools/windows7.txt: {new}")
        pe = struct.unpack_from("<I", b, 0x3C)[0]
        machine, sub = struct.unpack_from("<H", b, pe + 4)[0], struct.unpack_from("<HH", b, pe + 24 + 48)
        if machine != MACHINE.get(f.stem.removeprefix("LinkTok-")):
            say(f"es para otro procesador ({machine:#x})")
        print(f"{f.name}: {len(b) / 1048576:.2f} MB, {machine:#x}, {len(asked)} funciones de Windows")
sys.exit("\n".join(bad) or 0)
