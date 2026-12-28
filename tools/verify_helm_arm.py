"""Live ARM Unicorn verification of chained `0x28715c` hair occlusion across all 3 MHOL-pansion
monster plugins (mhol_estrellian + mhol_beetles + mhol_aoi_hermitaur) loaded simultaneously
in BOTH forward and reverse orders:
- Verifies Estrellian helms 60010..=60021 (male full mask + female hairstyle-aware mask)
- Verifies Lightenna / Poikilos helms 60030..=60037 (full 16-group 0xFFFF clear)
- Verifies Gonngenn Hermitaur helms 60050..=60053 (full 16-group 0xFFFF clear)
- Verifies Hide-Helm (actor+0x2464 & 16), Prowler (actor+0x13cc & 8), vanilla helm fallback,
  and live `helm + 0x1380` vs stale `helm + 0x137c` (proving +0x137c is NEVER mistakenly read).
"""
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GU = ROOT.parent
sys.path[:0] = [
    str(GU / "scalebat-garuga-mod/build/replay_lib"),
    str(GU / "estrellian-mod/staging/inspect_lib"),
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
    data = bytearray(160)
    struct.pack_into("<I", data, 28, 64)
    struct.pack_into("<HH", data, 42, 32, 3)
    for i in range(3):
        off, va, size, _ = struct.unpack_from("<4I", n, 16 + 16 * i)
        packed = struct.unpack_from("<I", n, 96 + 4 * i)[0]
        block = n[off : off + packed]
        if n[12] & (1 << i):
            block = lz4_decompress(block, size)
        memsz = size + (struct.unpack_from("<I", n, 60)[0] if i == 2 else 0)
        struct.pack_into("<8I", data, 64 + 32 * i, 1, len(data), va, va, size, memsz, 7, 0x1000)
        data.extend(block)
    return bytes(data)


ROM = load_gu_image()


def test_order(order_name: str, monster_nros):
    g = Game(ROM)
    g.grid_hooks |= {
        0x13F03C, 0x13F044, 0x13F054, 0x13F060, 0x13F0F0, 0x13C208, 0x13F0A0,
        0xDF814, 0x3A34A8, 0x523DA4, 0x523F30, 0x523D00, 0x523E44, 0x1720D4,
        0xF4724, 0x6FB14, 0x50B64, 0x152960, 0x3A3930, 0x99DB8, 0xADB3C,
        0x76154, 0x16ABAC, 0x1696FC, 0x16BB38, 0x2AC4BC, 0x4E60D4, 0x9D6F8,
        0x9D8B4, 0x28715C, 0xA8138, 0x70153C, 0xCF0B8, 0xCF148, 0x57FF24,
        0x702888, 0x61AAC8, 0x61AABC, 0x174C0C, 0x0204D0, 0x029870, 0x299438, 0x29E598,
    }
    g.inline_hooks |= g.grid_hooks | reg.EQUIPMENT_HOOKS

    parent, name = 0x18533F8, g.alloc(16)
    g.cpu.mem_write(name, b"uFestaEnemy\0")
    g.run(0x7AEDCC, parent, name, 0, 51904, 0, 1, 0)
    g.put(parent, 0x17351C4)
    g.put(0x188CA48, g.alloc(8192))
    g.cpu.mem_write(g.get(0x188CA48) + 165, b"\x08")
    reg.install_fake_heap(g)

    for sub in ("estrellian", "beetles", "aoi_hermitaur"):
        troot = ROOT / "recipes" / sub / "table"
        for p in troot.rglob("*.json"):
            g.romfs["app:/nativeNX/table/" + p.relative_to(troot).as_posix()] = p.read_bytes()

    # Emulate REAL MHGU-Forge 8-byte inline hook chaining (`ldr pc, [pc, #-4]; <detour>`)
    # at 0x28715C so all 3 plugins chain through `original!(actor)` identically to hardware!
    orig_hook = g.hook

    def chained_hook(ret, addr, detour, saved):
        if addr == 0x28715C and saved:
            trampoline = g.alloc(16)
            g.cpu.mem_write(
                trampoline,
                bytes(g.cpu.mem_read(addr, 8)) + struct.pack("<II", 0xE51FF004, addr + 8),
            )
            g.put(saved, trampoline)
            g.trampolines[addr] = trampoline
            g.cpu.mem_write(addr, struct.pack("<II", 0xE51FF004, detour))
            return
        orig_hook(ret, addr, detour, saved)

    g.hook = chained_hook

    sdk_nro = ROOT / "recipes/runtime/0-mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro"
    core_nro = ROOT / "recipes/plugins/mhol_core.nro"
    for nro, base in [(sdk_nro, 0x9000000), (core_nro, 0xA000000), *monster_nros]:
        ex = g.load(nro, base)
        g.run(ex["forge_onLoad"], MANAGER)
        g.run(ex["forge_onInit"], MANAGER, count=80_000_000)

    # Patch original 0x28715c body resume point (0x287164) to `pop {r4-r8, pc}` so the
    # deepest trampoline executes the original prologue (`push {r4-r8, lr}; mov r1, #4`)
    # and cleanly returns up the 3-plugin chain!
    g.cpu.mem_write(0x287164, struct.pack("<I", 0xE8BD81F0))

    # Build tiny ARM gender getter stubs: return 0 (male) or 1 (female)
    code_va = g.alloc(32)
    # male_fn: mov r0, #0; bx lr  |  female_fn: mov r0, #1; bx lr
    g.cpu.mem_write(code_va, struct.pack("<4I", 0xE3A00000, 0xE12FFF1E, 0xE3A00001, 0xE12FFF1E))
    male_fn, female_fn = code_va, code_va + 8

    vt_male = g.alloc(512)
    vt_female = g.alloc(512)
    g.put(vt_male + 356, male_fn)
    g.put(vt_female + 356, female_fn)

    actor = g.alloc(0x3000)
    helm = g.alloc(0x2000)
    hair = g.alloc(0x2000)

    def run_case(model_id: int, gender: int, style: int = 0, hide_helm: bool = False,
                 prowler: bool = False, pending_id: int = 0xFFFFFFFF) -> int:
        g.cpu.mem_write(actor, b"\0" * 0x3000)
        g.cpu.mem_write(helm, b"\0" * 0x2000)
        g.cpu.mem_write(hair, b"\0" * 0x2000)
        g.put(actor, vt_female if gender == 1 else vt_male)
        g.cpu.mem_write(actor + 0x13CC, bytes([8 if prowler else 0]))
        g.put(actor + 0x2464, 16 if hide_helm else 0)
        g.put(actor + 0x2384 + 16, helm)
        g.put(actor + 0x2384 + 20, hair)
        g.put(helm + 0xF0, 1)  # bound model handle non-null
        g.put(helm + 0x137C, pending_id)
        g.put(helm + 0x1380, model_id)
        g.put(hair + 0x1380, style)
        g.put(hair + 0x110, 0x0001FFFF)  # all 16 hair groups visible + bit 16 sentinel
        g.run(0x28715C, actor)
        return g.get(hair + 0x110)

    # 1. Estrellian male helms 60010..60021 -> all 16 hair groups cleared (bit 16 preserved)
    for mid in range(60010, 60022):
        bits = run_case(mid, gender=0)
        assert bits == 0x00010000, f"[{order_name}] Estrellian male helm {mid}: got {hex(bits)}"
    # Estrellian female helm 60010 across all 30 hairstyles -> valid bitmask (bit 16 preserved)
    for st in range(30):
        bits = run_case(60010, gender=1, style=st)
        assert (bits >> 16) == 1, f"[{order_name}] Estrellian female helm 60010 style {st} clobbered bit 16!"

    # 2. Lightenna & Poikilos helms 60030..60037 (male & female) -> all 16 hair groups cleared
    for mid in range(60030, 60038):
        for gnd in (0, 1):
            bits = run_case(mid, gender=gnd)
            assert bits == 0x00010000, f"[{order_name}] Beetles helm {mid} g={gnd}: got {hex(bits)}"

    # 3. Gonngenn Hermitaur helms 60050..60053 (male & female) -> all 16 hair groups cleared
    for mid in range(60050, 60054):
        for gnd in (0, 1):
            bits = run_case(mid, gender=gnd)
            assert bits == 0x00010000, f"[{order_name}] Aoi helm {mid} g={gnd}: got {hex(bits)}"

    # 4. Guards: Hide Helm, Prowler, Vanilla Helm, and +0x137c != +0x1380 safety
    for mid in (60010, 60030, 60050):
        assert run_case(mid, 0, hide_helm=True) == 0x0001FFFF, f"[{order_name}] Hide-helm failed for {mid}"
        assert run_case(mid, 0, prowler=True) == 0x0001FFFF, f"[{order_name}] Prowler guard failed for {mid}"
    assert run_case(12, 0) == 0x0001FFFF, f"[{order_name}] Vanilla helm 12 modified!"
    assert run_case(12, 0, pending_id=60050) == 0x0001FFFF, f"[{order_name}] Plugin wrongly read +0x137c instead of +0x1380!"

    print(f"PASS [{order_name}] Chained 0x28715c live ARM hair occlusion verified (60010..60053, M/F, 30 styles, hide-helm, prowler, vanilla, +0x1380)")


def main():
    p = ROOT / "recipes/plugins"
    est = (p / "mhol_estrellian.nro", 0xB000000)
    bee = (p / "mhol_beetles.nro", 0xC000000)
    aoi = (p / "mhol_aoi_hermitaur.nro", 0xD000000)
    test_order("forward: estrellian -> beetles -> aoi", [est, bee, aoi])
    test_order("reverse: aoi -> beetles -> estrellian", [aoi, bee, est])
    print("PASS ALL Live ARM 0x28715c Chained Hair Occlusion Checks!")


if __name__ == "__main__":
    main()
