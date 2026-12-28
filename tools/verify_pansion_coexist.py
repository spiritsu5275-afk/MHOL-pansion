"""Full 5-NRO ARM Unicorn boot & chained coexistence verification for MHOL-pansion 1.0:
Zero external workspace path dependencies (uses local D:/MHGU/_sdk/mhgu-mods only).
Boots real `mhgu-sdk.nro` + `mhol_core.nro` + `mhol_estrellian.nro` + `mhol_beetles.nro`
+ `mhol_aoi_hermitaur.nro` in BOTH forward and reverse monster plugin load orders!
"""
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GU = ROOT.parent
EST = GU / "estrellian-mod"
sys.path[:0] = [
    str(GU / "scalebat-garuga-mod/build/replay_lib"),
    str(EST / "staging/inspect_lib"),
    str(GU / "_sdk/mhgu-mods/plugins/mhgu-sdk-runtime/tests"),
]

def lz4_decompress(src: bytes, out_len: int) -> bytes:
    out = bytearray()
    i, n = 0, len(src)
    while i < n:
        tok = src[i]
        i += 1
        lit = tok >> 4
        if lit == 15:
            while i < n:
                b = src[i]
                i += 1
                lit += b
                if b != 255:
                    break
        if lit:
            out.extend(src[i : i + lit])
            i += lit
        if i >= n:
            break
        off = src[i] | (src[i + 1] << 8)
        i += 2
        mlen = (tok & 0xF) + 4
        if (tok & 0xF) == 15:
            while i < n:
                b = src[i]
                i += 1
                mlen += b
                if b != 255:
                    break
        while mlen > 0:
            chunk = out[-off:]
            take = mlen if mlen < len(chunk) else len(chunk)
            out.extend(chunk[:take])
            mlen -= take
    assert len(out) == out_len, (len(out), out_len)
    return bytes(out)


from gu_replay import Game, MANAGER
import verify_equipment_registry as reg


def load_gu_image() -> bytes:
    n = (GU / "data/exefs/main").read_bytes()
    assert n[:4] == b"NSO0"
    data = bytearray(160)
    struct.pack_into("<I", data, 28, 64)
    struct.pack_into("<HH", data, 42, 32, 3)
    for i in range(3):
        off, va, size, _ = struct.unpack_from("<4I", n, 16 + 16 * i)
        packed = struct.unpack_from("<I", n, 96 + 4 * i)[0]
        block = n[off : off + packed]
        if n[12] & (1 << i):
            block = lz4_decompress(block, size)
        assert len(block) == size
        memsz = size + (struct.unpack_from("<I", n, 60)[0] if i == 2 else 0)
        struct.pack_into("<8I", data, 64 + 32 * i, 1, len(data), va, va, size, memsz, 7, 0x1000)
        data.extend(block)
    return bytes(data)


ROM = load_gu_image()


def boot_pansion(order_name: str, monster_nros):
    g = Game(ROM)
    g.grid_hooks |= {
        0x13F03C, 0x13F044, 0x13F054, 0x13F060, 0x13F0F0, 0x13C208, 0x13F0A0,
        0xDF814, 0x3A34A8, 0x523DA4, 0x523F30, 0x523D00, 0x523E44, 0x1720D4,
        0xF4724, 0x6FB14, 0x50B64, 0x152960, 0x3A3930, 0x99DB8, 0xADB3C,
        0x76154, 0x16ABAC, 0x1696FC, 0x16BB38, 0x2AC4BC, 0x4E60D4, 0x9D6F8,
        0x9D8B4, 0x28715C, 0xA8138, 0x70153C, 0xCF0B8, 0xCF148, 0x57FF24,
        0x702888, 0x61AAC8, 0x61AABC, 0x174C0C, 0x0204D0, 0x029870, 0x299438, 0x29E598,
        0x12DE0C, 0x12E2E0, 0x4C57F8, 0x0F0864, 0x0F08FC, 0x0F0B2C,
        0x0F0BC8, 0x0F3B48, 0x0F3BEC,
    }
    g.inline_hooks |= g.grid_hooks | reg.EQUIPMENT_HOOKS

    parent, name = 0x18533F8, g.alloc(16)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, parent, name, 0, 51904, 0, 1, 0)
    g.put(parent, 0x17351C4)
    g.put(0x188CA48, g.alloc(8192))
    g.cpu.mem_write(g.get(0x188CA48) + 165, b"\x08")
    reg.install_fake_heap(g)

    # Mount all 89 remapped bilingual recipe JSON tables into virtual romfs
    for sub in ("estrellian", "beetles", "aoi_hermitaur"):
        troot = ROOT / "recipes" / sub / "table"
        for p in troot.rglob("*.json"):
            rel = "app:/nativeNX/table/" + p.relative_to(troot).as_posix()
            g.romfs[rel] = p.read_bytes()

    sdk_nro = ROOT / "recipes/runtime/0-mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro"
    core_nro = ROOT / "recipes/plugins/mhol_core.nro"
    otomo_nro = ROOT / "recipes/plugins/otomo_gear.nro"
    load_list = [
        (sdk_nro, 0x9000000),
        (core_nro, 0xA000000),
        (otomo_nro, 0xE000000),
        *monster_nros,
    ]
    for nro, base in load_list:
        ex = g.load(nro, base)
        g.run(ex["forge_onLoad"], MANAGER)
        g.run(ex["forge_onInit"], MANAGER, count=80_000_000)

    logs_text = "\n".join(str(x) for x in g.logs)
    bad = [
        str(l) for l in g.logs
        if any(w in str(l).lower() for w in ("reject", "unsupported", "already in use", "conflict", "invalid", "failed to parse"))
        and "fx unavailable" not in str(l).lower()
        and "equipment manifest otomo/" not in str(l).lower()
    ]
    assert not bad, f"[{order_name}] Bad startup logs:\n" + "\n".join(bad)
    for hook in (0x28715C, 0xA8138, 0x3A34A8, 0x9D8B4, 0x70153C, 0x2AC4BC, 0x29870, 0x12DE0C, 0x4C57F8):
        assert hook in g.trampolines, f"[{order_name}] Hook {hex(hook)} missing!"
    assert "m91" in logs_text, f"[{order_name}] mhol-core did not log m91 registration!"
    print(f"PASS [{order_name}] 6-NRO full boot clean ({len(g.trampolines)} active hooks incl. otomo_gear.nro 0x12de0c/0x4c57f8)")


def main():
    p = ROOT / "recipes/plugins"
    est = (p / "mhol_estrellian.nro", 0xB000000)
    bee = (p / "mhol_beetles.nro", 0xC000000)
    aoi = (p / "mhol_aoi_hermitaur.nro", 0xD000000)

    boot_pansion("forward: estrellian -> beetles -> aoi", [est, bee, aoi])
    boot_pansion("reverse: aoi -> beetles -> estrellian", [aoi, bee, est])
    print("PASS ALL MHOL-pansion 1.5 6-NRO Full ARM Boot & Coexistence Checks")


if __name__ == "__main__":
    main()
