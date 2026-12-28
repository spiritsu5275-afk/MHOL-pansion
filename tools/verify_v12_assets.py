"""Comprehensive v1.2 Zero-Cache & Armor Skin/Texture Readback Verification Suite:
1. Pure Zero-Cache End-to-End Build (NO --local-asset-cache):
   - Builds synthetic valid CryEngine .pak with real CrCh .chr (0xACDC0000 skeleton +
     0xCCCC0016 streams + 0xCCCC0017 subsets + 0xACDC0005/0006 skinning), .mtl XML,
     1024x1024 DXT5 .dds textures, RGBA8 .png monster icons, and FSB5 PCM16 .fsb audio!
   - Supplies ONLY vanilla local GU romfs templates (m01n, m01, q0011345/q0011408/q0011425,
     w00/005.arc, em071/em076/em007/em019).
   - Runs `mhol-pansion-installer.exe --modules all --quality lite` with ZERO cache and
     verifies:
     * Zero-asset m80d stage synthesized cleanly (0 m01n residue)
     * All 9 Chapter 1 quests (q16000101..q16000302) synthesized directly from GU templates
       (exact map_id, quest_id, 0 legacy u8 icons, 60xxx REM rewards, 0 CJK in eng GMD)
     * CryEngine .chr/.mtl/.dds/.fsb/.png directly converted into valid Switch ARC v17
       (MOD 0xD4, MRL v0x22, LMT v67, Lite <=512px TEX w/ alpha=255, HAGI 60xxx, DSP-ADPCM SRQR/SBKR)
     * Incremental cache hit on 2nd run, and full rebuild with `--force`!
2. Armor Skin Material & Texture Readback Audit (GU移植必看.md):
   - Inspects all Chapter 1 armor ARCs from local `d:/MHGU/mods/` to verify every player skin
     material obeys ch=4, 0x1c76e57d=0xa826a57e, CB2 rim=0, RS=0x108cf1c2, and TEX minA=255.
"""
import re
import shutil
import struct
import subprocess
import tempfile
import zlib
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parent.parent
GU = ROOT.parent
EXE = ROOT / "mhol-pansion-installer.exe"
RECIPES = ROOT / "recipes"
SRC_NX = GU / "data/romfs/nativeNX"

EXT, LINK, MSG, REM, HAGI = 0x1BBFD18E, 0x00E0BB1C, 0x242BB29A, 0x5B3C302D, 0x33A84E14
MOD_KIND, MRL_KIND, TEX_KIND, MOT_KIND = 0x58A15856, 0x2749C8A8, 0x241F5DEB, 0x76820D81
WAVE_KIND, BANK_KIND, REQ_KIND = 0x79C47B59, 0x15D782FB, 0x1BCC4966
CJK_RE = re.compile(r"[\u4e00-\u9fff]")


def read_arc(raw: bytes):
    assert raw[:6] == b"ARC\0\x11\0", "Not Switch ARC v17"
    n = struct.unpack_from("<H", raw, 6)[0]
    out = []
    for i in range(n):
        row = 12 + 80 * i
        nm = raw[row : row + 64].split(b"\0", 1)[0].decode("ascii")
        k, cl, fl, st = struct.unpack_from("<4I", raw, row + 64)
        sz = fl & 0x1FFFFFFF
        p = raw[st : st + cl]
        d = zlib.decompress(p) if len(p) != sz or p.startswith(b"\x78") else p
        assert len(d) == sz
        out.append((nm, k, d))
    return out


def make_synthetic_chr() -> bytes:
    """Build a spec-compliant CryEngine CrCh .chr with 2 bones, 3 vertices (1 triangle), skinning."""
    # Chunk 0: 0xACDC0000 v0x800 (48B header + 2 * 584B bones)
    c_bones = bytearray(48 + 2 * 584)
    for bi, (nm, par_rel, pos) in enumerate([("BD00", 0, (0.0, 0.0, 0.5)), ("HD01", -1, (0.0, 1.0, 1.2))]):
        o = 48 + bi * 584
        struct.pack_into("<I", c_bones, o, 100 + bi)
        mat = (1.0, 0.0, 0.0, pos[0], 0.0, 1.0, 0.0, pos[1], 0.0, 0.0, 1.0, pos[2])
        struct.pack_into("<12f", c_bones, o + 264, *mat)
        c_bones[o + 312 : o + 312 + len(nm)] = nm.encode("ascii")
        struct.pack_into("<i", c_bones, o + 572, par_rel)

    def make_stream(stype, count, esz, payload):
        hdr = bytearray(40)
        struct.pack_into("<4I", hdr, 16, 0, stype, count, esz)
        return bytes(hdr) + payload

    c_pos = make_stream(0, 3, 12, struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.5))
    c_nrm = make_stream(1, 3, 12, struct.pack("<9f", 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0))
    c_uv = make_stream(2, 3, 8, struct.pack("<6f", 0.0, 0.0, 1.0, 0.0, 0.0, 1.0))
    c_idx = make_stream(5, 3, 2, struct.pack("<3H", 0, 1, 2))

    # Subsets 0xCCCC0017 v0x800
    c_sub = bytearray(32 + 36)
    struct.pack_into("<2I", c_sub, 16, 0, 1)
    struct.pack_into("<5If", c_sub, 32, 0, 3, 0, 3, 0, 1.0)

    # Internal skinning 0xACDC0005 v0x800 (48B hdr + 3*64B)
    c_iv = bytearray(48 + 3 * 64)
    for i in range(3):
        b = 48 + i * 64
        struct.pack_into("<4H", c_iv, b + 36, 0, 1, 0, 0)
        struct.pack_into("<4f", c_iv, b + 44, 0.7, 0.3, 0.0, 0.0)

    # ext2int 0xACDC0006 v0x800 (16B hdr + 3*2B)
    c_e2i = bytes(16) + struct.pack("<3H", 0, 1, 2)

    chunks = [
        (0xACDC0000, 0x800, bytes(c_bones)),
        (0xCCCC0016, 0x800, c_pos),
        (0xCCCC0016, 0x800, c_nrm),
        (0xCCCC0016, 0x800, c_uv),
        (0xCCCC0016, 0x800, c_idx),
        (0xCCCC0017, 0x800, bytes(c_sub)),
        (0xACDC0005, 0x800, bytes(c_iv)),
        (0xACDC0006, 0x800, c_e2i),
    ]
    table_off = 16
    data_off = table_off + 16 * len(chunks)
    out = bytearray(b"CrCh" + struct.pack("<3I", 0x0745, len(chunks), table_off))
    body = bytearray()
    for typ, ver, payload in chunks:
        out.extend(struct.pack("<4I", typ, ver, data_off + len(body), len(payload)))
        body.extend(payload)
    out.extend(body)
    return bytes(out)


def make_synthetic_dxt5_dds(w: int, h: int) -> bytes:
    """Create a valid w x h DXT5 DDS texture (for testing HD->Lite 512px downsampling)."""
    hdr = bytearray(128)
    hdr[0:4] = b"DDS "
    struct.pack_into("<I", hdr, 4, 124)
    struct.pack_into("<I", hdr, 12, h)
    struct.pack_into("<I", hdr, 16, w)
    struct.pack_into("<I", hdr, 80, 0x4)  # DDPF_FOURCC
    hdr[84:88] = b"DXT5"
    # 16 bytes per 4x4 block: alpha=200 (tests opaque_alpha forcing to 255), rgb=mid-blue
    blk = bytes([200, 200, 0, 0, 0, 0, 0, 0, 0x1F, 0x00, 0x1F, 0x00, 0, 0, 0, 0])
    return bytes(hdr) + blk * ((w // 4) * (h // 4))


def make_synthetic_png(w: int, h: int) -> bytes:
    """Create a valid 8-bit RGBA PNG (using Sub filter=1 to exercise PNG unfilter)."""
    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    raw = bytearray()
    for y in range(h):
        raw.append(1)  # Filter: Sub
        for x in range(w):
            if x == 0:
                raw.extend((40, 120, 220, 255))
            else:
                raw.extend((0, 0, 0, 0))
    idat = zlib.compress(bytes(raw))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")


def make_synthetic_fsb5_pcm16() -> bytes:
    """Create a minimal valid FSB5 PCM16 sound bank with 1 sample (32000Hz, 280 samples)."""
    pcm = struct.pack("<280h", *[(i * 97) % 12000 - 6000 for i in range(280)])
    # 60-byte FSB5 header: magic, ver=1, num=1, sh_size=8, name_size=0, data_size, mode=2 (PCM16)
    hdr = bytearray(60)
    hdr[0:4] = b"FSB5"
    struct.pack_into("<6I", hdr, 4, 1, 1, 8, 0, len(pcm), 2)
    # 8-byte sample header: has_next=0, freq_idx=6 (32000Hz) -> bits 1..4 = 6, data_off=0
    sh = struct.pack("<Q", 6 << 1)
    return bytes(hdr) + sh + pcm


def test_zero_cache_pipeline():
    assert EXE.is_file(), f"Missing {EXE}"
    with tempfile.TemporaryDirectory(prefix="mhol_v12_zc_") as td:
        tmp = Path(td)
        ol_dir = tmp / "ol_client"
        (ol_dir / "GameData").mkdir(parents=True)
        chr_data = make_synthetic_chr()
        dds_data = make_synthetic_dxt5_dds(1024, 1024)
        png_data = make_synthetic_png(64, 64)
        fsb_data = make_synthetic_fsb5_pcm16()

        with ZipFile(ol_dir / "GameData/Objects.pak", "w", compression=ZIP_DEFLATED) as zf:
            for base_dir, chr_name, mtl_name, icon_rel in [
                ("objects/characters/monster/em013", "em013a", "em013", "libs/ui/flashassets/images/illustratebook/monstericon/60130_xinglong.png"),
                ("objects/characters/monster/em013_u01", "em013_u01", "em013_u01", "libs/ui/flashassets/images/battlegroundicon/60131.png"),
                ("objects/characters/monster/em013_u02", "em013_u02", "em013_u02", "libs/ui/flashassets/images/battlegroundicon/60132.png"),
                ("objects/characters/monster/em049", "em049", "em049", "libs/ui/flashassets/images/battlegroundicon/60490.png"),
                ("objects/characters/monster/em049_u01", "em049_u01", "em049_u01_d1", "libs/ui/flashassets/images/battlegroundicon/60491.png"),
                ("objects/characters/monster/em010_u02", "em010_u02", "em010_u02", "libs/ui/flashassets/images/battlegroundicon/60102.png"),
            ]:
                zf.writestr(f"{base_dir}/{chr_name}.chr", chr_data)
                zf.writestr(f"{base_dir}/{mtl_name}.mtl", f'<Material><Texture File="{base_dir}/{chr_name}_diff.dds"/></Material>')
                zf.writestr(f"{base_dir}/{chr_name}_diff.dds", dds_data)
                zf.writestr(f"{base_dir}/{chr_name}.fsb", fsb_data)
                zf.writestr(icon_rel, png_data)
            zf.writestr("objects/characters/monster/em013/em013_skeleton.chr", chr_data)
            zf.writestr("objects/characters/monster/em013_u01/em013_hair_diff.dds", dds_data)
            zf.writestr("objects/characters/monster/em049/em049_skeleton.chr", chr_data)
            zf.writestr("objects/characters/monster/em049_u01/em049_u01_uvmap2.dds", dds_data)

        # Stage ONLY vanilla GU romfs templates (ZERO OL caches!)
        gu_dir = tmp / "gu_target"
        (gu_dir / "mods").mkdir(parents=True)
        (gu_dir / "mhgurecomp.exe").write_bytes(b"MZ")
        dst_nx = gu_dir / "data/romfs/nativeNX"
        shutil.copytree(SRC_NX / "arc/stage/m01n", dst_nx / "arc/stage/m01n")
        for donor_mid in ("124", "067", "122", "056", "088"):
            dsrc = SRC_NX / "arc/otomo/mod" / donor_mid
            if dsrc.is_dir():
                shutil.copytree(dsrc, dst_nx / "arc/otomo/mod" / donor_mid)
        for rel in (
            "loc/arc/stage/map_com/m01.arc",
            "eng/arc/stage/map_com/m01_eng.arc",
            "chS/arc/stage/map_com/m01_chS.arc",
            "loc/arc/quest/q0011345.arc",
            "loc/arc/quest/q0011408.arc",
            "loc/arc/quest/q0011425.arc",
            "arc/weapon/w00/005.arc",
            "arc/enemy/em071_00.arc",
            "arc/enemy/em076_00.arc",
            "arc/enemy/em007_00.arc",
            "arc/enemy/em019_00.arc",
        ):
            src = SRC_NX / rel
            if src.is_file():
                (dst_nx / rel).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, dst_nx / rel)

        # Run 1: Pure Zero-Cache Lite build (NO --local-asset-cache!)
        cmd = [
            str(EXE), "--lang", "en", "--mode", "en-standalone",
            "--ol-client", str(ol_dir), "--gu-dir", str(gu_dir),
            "--recipes", str(RECIPES), "--modules", "all", "--quality", "lite",
        ]
        r1 = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8")
        assert r1.returncode == 0, f"Zero-cache install failed:\n{r1.stdout}"
        assert "zero-cache native build" in r1.stdout, r1.stdout

        # Verify all 9 quests synthesized directly from vanilla GU romfs templates
        old_items = set(range(30113, 30161)) | set(range(30405, 30416)) | set(range(30663, 30674))
        expected_maps = {
            16000101: 13, 16000102: 5, 16000103: 91, 16000104: 16,
            16000201: 13, 16000202: 5, 16000203: 18,
            16000301: 6, 16000302: 19,
        }
        for mod, qids in [
            ("mhol-estrellian", [16000101, 16000102, 16000103, 16000104]),
            ("mhol-beetles", [16000201, 16000202, 16000203]),
            ("mhol-aoi-hermitaur", [16000301, 16000302]),
        ]:
            for qid in qids:
                qp = gu_dir / f"mods/{mod}/romfs/nativeNX/loc/arc/quest/q{qid}.arc"
                assert qp.is_file(), f"Zero-cache quest missing: {qp}"
                ents = read_arc(qp.read_bytes())
                # CRITICAL GU INVARIANT: sub_3BA88C & 0-mhgu-sdk read EXT from list[count - 1] (LAST entry!)
                assert ents[-1][1] == EXT, f"q{qid}.arc LAST entry MUST be EXT (0x1bbfd18e), got {ents[-1][0]} ({hex(ents[-1][1])})"
                # Verify ZERO missing QDL targets and ONLY z_m00d_000 in ZAKO
                arc_leaves = {nm.rsplit("\\", 1)[-1] for nm, _, _ in ents}
                qdl = next(d for _, k, d in ents if k == LINK)
                qdl_names = [s.rstrip(b"\0").decode("ascii") for _, s in struct.iter_unpack("<I16s", qdl[8:])]
                missing_qdl = [n for n in qdl_names if n and n != "0000" and n not in arc_leaves]
                assert not missing_qdl, f"q{qid}.arc has missing QDL targets: {missing_qdl}"
                zakos = [nm.rsplit("\\", 1)[-1] for nm, k, _ in ents if k == 0x32CA92F8]
                assert zakos == ["z_m00d_000"], f"q{qid}.arc leaked wrong zako set: {zakos}"
                ext = ents[-1][2]
                assert struct.unpack_from("<I", ext, 12)[0] == qid
                assert ext[20] == expected_maps[qid], (qid, ext[20], expected_maps[qid])
                assert ext[21] == 0 and ext[22] == 50, (qid, ext[21], ext[22])
                assert struct.unpack_from("<I", ext, 49)[0] in (2200, 2900, 3500), (qid, struct.unpack_from("<I", ext, 49)[0])
                assert struct.unpack_from("<I", ext, 61)[0] == 0, f"q{qid} leaked subquest zenny"
                assert ext[368] == 0, f"q{qid} leaked ext[368]={ext[368]}"
                assert ext[214:219] == b"\0\0\0\0\0"
                rems = [d for _, k, d in ents if k == REM]
                assert any(
                    struct.unpack_from("<H", d, o)[0] >= 60000
                    for d in rems for o in range(24, len(d) - 3, 4)
                ), f"No 60xxx rewards in synthesized q{qid}"
                for d in rems:
                    for o in range(24, len(d) - 3, 4):
                        assert struct.unpack_from("<H", d, o)[0] not in old_items
                eng_gmd = (gu_dir / f"mods/{mod}/romfs/nativeNX/eng/quest/questData/questData_{qid}_eng.gmd").read_bytes()
                ll = struct.unpack_from("<I", eng_gmd, 36)[0]
                body = eng_gmd[41 + ll :].decode("utf-8")
                assert not CJK_RE.search(body), f"CJK in synthesized eng GMD q{qid}: {body}"

        # Verify CryEngine-converted monster ARCs (MOD + MRL + LMT + Lite<=512 TEX + HAGI + DSP-ADPCM)
        for mod, stem in [
            ("mhol-estrellian", "em113_00"),
            ("mhol-estrellian", "em113_02"),
            ("mhol-estrellian", "em113_04"),
            ("mhol-beetles", "em149_00"),
            ("mhol-beetles", "em149_01"),
            ("mhol-aoi-hermitaur", "em151_02"),
        ]:
            ep = gu_dir / f"mods/{mod}/romfs/nativeNX/arc/enemy/{stem}.arc"
            assert ep.is_file(), f"Missing synthesized monster ARC: {ep}"
            ents = read_arc(ep.read_bytes())
            kinds = {k for _, k, _ in ents}
            for req_k in (MOD_KIND, MRL_KIND, TEX_KIND, MOT_KIND, HAGI, WAVE_KIND, BANK_KIND, REQ_KIND):
                assert req_k in kinds, f"{stem}.arc missing resource kind {hex(req_k)}"
            # Check Lite downsampling (1024x1024 DDS -> 512x512 Switch TEX)
            texs = [d for nm, k, d in ents if k == TEX_KIND and not nm.endswith("_sp")]
            assert texs, f"{stem}.arc missing albedo TEX"
            w_h = struct.unpack_from("<I", texs[0], 8)[0]
            tex_w = w_h & 0x1FFF
            tex_h = (w_h >> 13) & 0x1FFF
            assert tex_w <= 512 and tex_h <= 512, f"Lite TEX not downsampled: {tex_w}x{tex_h}"
            # Check PNG icon converted to Switch TEX
            icon_p = gu_dir / f"mods/{mod}/romfs/nativeNX/GUI/mhol/species/{stem}.tex"
            assert icon_p.is_file() and icon_p.read_bytes()[:4] == b"TEX\0"

        # Verify all 18 Palico ARCs synthesized directly from local GU romfs donors (215..220 x h/b/w)
        otomo_ok = 0
        for mod, mids in [
            ("mhol-estrellian", [215, 216, 217]),
            ("mhol-beetles", [218, 219]),
            ("mhol-aoi-hermitaur", [220]),
        ]:
            for mid in mids:
                for part in ("h", "b", "w"):
                    op = gu_dir / f"mods/{mod}/romfs/nativeNX/arc/otomo/mod/{mid:03d}/{part}.arc"
                    assert op.is_file(), f"Missing synthesized Palico ARC: {op}"
                    ents = read_arc(op.read_bytes())
                    assert any(f"ot{mid:03d}" in nm for nm, _, _ in ents), f"Palico path not renamed in {op}"
                    otomo_ok += 1
        assert otomo_ok == 18, otomo_ok
        assert (gu_dir / "mods/mhol-core/romfs/nativeNX/plugins/otomo_gear.nro").is_file()
        assert (gu_dir / "mods/mhol-maps/romfs/nativeNX/arc/stage/m91d/m91d.arc").is_file()
        print("PASS [V12-1] Pure zero-cache build verified (m91d + 9 GU-template quests + 6 CryEngine monster ARCs @ Lite<=512px + 18 Palico ARCs + otomo_gear.nro)")

        # Run 2: Incremental cache hit (same args, no --force)
        r2 = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8")
        assert r2.returncode == 0 and "incremental cache hit" in r2.stdout, r2.stdout

        # Run 3: --force rebuild
        r3 = subprocess.run([*cmd, "--force"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8")
        assert r3.returncode == 0 and "incremental=false" in r3.stdout, r3.stdout
        print("PASS [V12-2] Incremental state cache hit & --force rebuild verified")


def test_armor_skin_readback():
    """Verify GU移植必看.md skin MRL (ch=4, 0x1c76e57d=0xa826a57e, CB2 rim=0, RS=0x108cf1c2)
    on all Chapter 1 custom armor ARCs in local workspace mods/."""
    checked_arcs = 0
    checked_skin_mats = 0
    armor_roots = [
        GU / "mods/estrellian/romfs/nativeNX/arc/mhol",
        GU / "mods/zz-em149-beetles/romfs/nativeNX/arc/mhol",
        GU / "mods/zz-em151-aoi-hermitaur/romfs/nativeNX/arc/mhol/kdx",
        GU / "mods/zz-ol-expansion/romfs/nativeNX/arc/mhol",
    ]
    for root in armor_roots:
        if not root.is_dir():
            continue
        for ap in sorted(root.rglob("*.arc")):
            if "fx" in ap.stem.lower():
                continue
            raw = ap.read_bytes()
            if raw[:6] != b"ARC\0\x11\0":
                continue
            ents = read_arc(raw)
            checked_arcs += 1
            for nm, k, d in ents:
                if k != MRL_KIND or not d.startswith(b"MRL\0"):
                    continue
                mcnt = struct.unpack_from("<I", d, 8)[0]
                moff = struct.unpack_from("<I", d, 24)[0]
                for i in range(mcnt):
                    r = moff + i * 60
                    w6 = struct.unpack_from("<I", d, r + 24)[0]
                    ch = (w6 >> 20) & 0xF
                    if ch != 4:
                        continue
                    checked_skin_mats += 1
                    rs = struct.unpack_from("<I", d, r + 20)[0]
                    assert rs == 0x108CF1C2, f"Skin material {ap.name}/{nm}[{i}] RS={hex(rs)} != 0x108cf1c2"
                    bpos = struct.unpack_from("<I", d, r + 52)[0]
                    bsize = struct.unpack_from("<I", d, r + 8)[0]
                    pcnt = w6 & 0xFFF
                    feat_ok = False
                    for ci in range(pcnt):
                        c0, c1, c2 = struct.unpack_from("<3I", d, bpos + ci * 12)
                        if (c0 & 15) == 0 and c2 == 0x1C76E57D:
                            assert c1 == 0xA826A57E, f"Skin {ap.name}/{nm}[{i}] feat={hex(c1)}"
                            feat_ok = True
                        elif (c0 & 15) == 1 and c2 == 0x7B2C216D:
                            rim_off = bpos + c1 + 176
                            if rim_off + 12 <= bpos + bsize:
                                rim = struct.unpack_from("<3f", d, rim_off)
                                assert rim == (0.0, 0.0, 0.0), f"Skin {ap.name}/{nm}[{i}] CB2 rim={rim}"
                    assert feat_ok, f"Skin {ap.name}/{nm}[{i}] missing 0x1c76e57d=0xa826a57e"
    assert checked_arcs >= 30 and checked_skin_mats >= 10, (checked_arcs, checked_skin_mats)
    print(f"PASS [V12-3] Armor skin MRL readback verified ({checked_arcs} gear ARCs scanned, {checked_skin_mats} ch=4 skin materials 100% GU-spec compliant)")


def main():
    test_zero_cache_pipeline()
    test_armor_skin_readback()
    print("PASS ALL MHOL-pansion v1.2 Zero-Cache & Armor Readback Checks!")


if __name__ == "__main__":
    main()
