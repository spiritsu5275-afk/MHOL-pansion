#!/usr/bin/env python3
"""Generate clean-room, zero-copyrighted-asset v2.0 build recipes for MHOL-pansion.

Outputs (all under mhol-pansion/recipes/):
  1. combat_tables.bin.z  - Author-created numeric combat tables (BDD/DTB/DTT/DTP/HAGI/HDE/HTS/EMC/AREA/option.lmt)
                            for all 9 monsters, with HAGI item IDs remapped 30xxx -> 60xxx.
  2. monster_builds.json.z - Pure metadata recipes (skeletons, draw groups, textures, animations, sounds, icons)
                            for all 9 monsters (em113_00..05, em149_00..01, em151_02).
  3. fx_builds.json.z     - Pure numeric FX emitter parameters referencing .dds/.cgf paths in the user's MHOL client
                            (ZERO embedded .cgf vertex buffers).
  4. gear_builds.json.z   - Pure metadata recipes for all 185 custom weapon & armor ARCs
                            (est, cal, arb, nby, nbyr, kdx) referencing .chr/.dds paths in the user's MHOL client
                            and donor bone rigs in the user's GU romfs.
"""
from __future__ import annotations

import csv
import json
import math
import pathlib
import re
import struct
import sys
import xml.etree.ElementTree as ET
import zlib

ROOT = pathlib.Path(r"d:\MHGU")
PANSION = ROOT / "mhol-pansion"
RECIPES = PANSION / "recipes"
EXP = ROOT / r"mods\zz-ol-expansion\romfs\nativeNX"

RAW = pathlib.Path(r"D:\MHOL-2.0-Local\Backups\Rebuild_20261212\raw")
XML = pathlib.Path(r"D:\MHOL-2.0-Local\Backups\Rebuild_20261212\xml")
TABLES = pathlib.Path(r"D:\MHOL-2.0-Local\Backups\Rebuild_20261212\tables\common\staticdata")
CAF_ROOT = pathlib.Path(r"D:\MHOL-2.0-Local\Backups\ClientAtlas_20261212\caf\raw\animations\monster")

ALL_MONSTERS = [
    "em113_00", "em113_01", "em113_02", "em113_03", "em113_04", "em113_05",
    "em149_00", "em149_01", "em151_02",
]

TABLE_KINDS = {
    0x1ac7b52d,  # BDD
    0x59d9c3da,  # DTBASE
    0x48e8ac29,  # DTTUNE
    0x1bbc291e,  # DTBPARTS
    0x33a84e14,  # HAGI
    0x70bb64ba,  # HDE
    0x5653c1b0,  # HTS
    0x3aabba02,  # EMC
    0x4bf84f6f,  # AREA_LINK
    0x56d892d0,  # AREA_SELECT
    0x197e4d7a,  # AREA_EAT
    0x15e98d21,  # MAP_INFO
}

WEAPONS_LIST = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12]
AOI_WEAPONS_LIST = [0, 1, 2, 3, 6, 7, 9, 10, 11, 12]
PARTS = ["helm", "body", "arm", "wst", "leg"]
WEAPON_LABELS = {
    0: "大剑", 1: "片手", 2: "锤", 3: "长枪", 6: "弩",
    7: "太刀", 8: "斩斧", 9: "铳枪", 10: "弓", 11: "双刀", 12: "狩猎笛",
}


def norm_rel(p: str) -> str:
    """Convert any absolute Rebuild raw/staging path to a clean lowercase relative MHOL client path."""
    s = p.replace("\\", "/")
    low = s.lower()
    raw_prefix = str(RAW).replace("\\", "/").lower().rstrip("/") + "/"
    if low.startswith(raw_prefix):
        s = s[len(raw_prefix):]
    elif "staging/textures/" in low:
        fn = s.rsplit("/", 1)[-1].lower()
        mapping = {
            "eye_diff.dds": "objects/characters/monster/em013/em013_eye_diff.dds",
            "body_diff.dds": "objects/characters/monster/em013/em013_body_diff.dds",
            "bei_diff.dds": "objects/characters/monster/em013/em013_bei_diff.dds",
            "head_diff.dds": "objects/characters/monster/em013/em013_head_diff.dds",
            "hair_diff.dds": "objects/characters/monster/em013_u01/em013_hair_diff.dds",
            "insect_diff.dds": "objects/characters/monster/em013/em013_insect_diff.dds",
            "m028_diff.dds": "objects/characters/monster/m028/m028_diff.dds",
            "m028_glow.dds": "objects/characters/monster/m028/m028_glow.dds",
            "glow.dds": "objects/characters/monster/em013/m013_glow.dds",
        }
        s = mapping[fn]
    elif "staging_u02/textures/" in low:
        fn = s.rsplit("/", 1)[-1].lower()
        mapping = {
            "eye_diff.dds": "objects/characters/monster/em013_u02/em013_u02_eye_diff.dds",
            "body_diff.dds": "objects/characters/monster/em013_u02/em013_u02_body_diff.dds",
            "bei_diff.dds": "objects/characters/monster/em013_u02/em013_u02_bei_diff.dds",
            "head_diff.dds": "objects/characters/monster/em013_u02/em013_u02_head_diff.dds",
            "hair_diff.dds": "objects/characters/monster/em013_u02/em013_u02_hair_diff.dds",
            "insect_diff.dds": "objects/characters/monster/em013_u02/em013_u02_insect_diff.dds",
            "m028_diff.dds": "objects/characters/monster/m028_u02/m028_u02_diff.dds",
            "m028_glow.dds": "objects/characters/monster/m028/m028_glow.dds",
            "glow.dds": "objects/characters/monster/em013_u02/em013_u02_glow.dds",
        }
        s = mapping[fn]
    elif low.startswith("d:/") or low.startswith("c:/"):
        raise ValueError(f"Unmapped absolute path: {p}")
    return s.lstrip("/").lower()


def parse_arc(path: pathlib.Path):
    b = path.read_bytes()
    assert b[:4] == b"ARC\0", path
    ver, cnt = struct.unpack_from("<HH", b, 4)
    hdr = 12 if ver >= 17 else 8
    entries = []
    for i in range(cnt):
        o = hdr + i * 80
        name = b[o:o + 64].split(b"\0", 1)[0].decode("ascii", "replace")
        kind, csize, usize, doff = struct.unpack_from("<4I", b, o + 64)
        entries.append((name, kind, zlib.decompress(b[doff:doff + csize])))
    return entries


def remap_hagi_bytes(raw: bytes, imap: dict[int, int]) -> tuple[bytes, int]:
    """Remap PSB/HAGI carve item IDs (u16 at rows starting at byte 26, stride 4, +2)."""
    buf = bytearray(raw)
    edits = 0
    if len(buf) >= 30 and struct.unpack_from("<I", buf, 0)[0] == 0x14120103:
        off = 26
        while off + 4 <= len(buf):
            w, q, item_id = struct.unpack_from("<BBH", buf, off)
            if w != 255 and item_id in imap:
                struct.pack_into("<H", buf, off + 2, imap[item_id])
                edits += 1
            off += 4
    return bytes(buf), edits


def build_combat_tables():
    id_remap = json.loads((RECIPES / "id_remap.json").read_bytes())
    imap = {int(k): int(v) for k, v in id_remap["items"].items()}

    out = bytearray(b"MCT1")
    out.extend(struct.pack("<I", len(ALL_MONSTERS)))
    total_entries = 0
    total_hagi_edits = 0

    for stem in ALL_MONSTERS:
        ents = parse_arc(EXP / "arc/enemy" / f"{stem}.arc")
        picked = []
        for name, kind, data in ents:
            if kind in TABLE_KINDS or (kind == 0x76820d81 and "option" in name.lower()):
                if kind == 0x33a84e14:
                    data, n = remap_hagi_bytes(data, imap)
                    total_hagi_edits += n
                picked.append((name, kind, data))
        stem_b = stem.encode("ascii")
        out.extend(struct.pack("<H", len(stem_b)))
        out.extend(stem_b)
        out.extend(struct.pack("<H", len(picked)))
        for name, kind, data in picked:
            nb = name.encode("ascii")
            out.extend(struct.pack("<H", len(nb)))
            out.extend(nb)
            out.extend(struct.pack("<II", kind, len(data)))
            out.extend(data)
            total_entries += 1

    z = zlib.compress(bytes(out), 9)
    (RECIPES / "combat_tables.bin.z").write_bytes(z)
    print(f"[1/4] combat_tables.bin.z: {len(ALL_MONSTERS)} monsters, {total_entries} tables, "
          f"{total_hagi_edits} HAGI IDs remapped, raw={len(out)}B -> zlib={len(z)}B")


def index_fsb_samples(folders: list[str]) -> dict[str, tuple[str, str]]:
    """Index sample_name_lower -> (rel_fsb_path, exact_sample_name_lower) across FSB5 banks."""
    out = {}
    for folder in folders:
        d = RAW / "sounds" / folder
        if not d.is_dir():
            continue
        for f in sorted(d.glob("*.fsb")):
            raw = f.read_bytes()
            if not raw.startswith(b"FSB5"):
                continue
            n, h, s, size, mode = struct.unpack_from("<5I", raw, 8)
            pos = 60
            for i in range(n):
                entry = struct.unpack_from("<Q", raw, pos)[0]
                pos += 8
                more = entry & 1
                while more:
                    extra = struct.unpack_from("<I", raw, pos)[0]
                    pos += 4 + ((extra >> 1) & 0xffffff)
                    more = extra & 1
                p = 60 + h + struct.unpack_from("<I", raw, 60 + h + 4 * i)[0]
                nm = raw[p:raw.index(0, p)].decode("gb18030", errors="replace").lower()
                rel = f"sounds/{folder}/{f.name}".lower()
                out.setdefault(nm, (rel, nm))
    return out


def build_caf_index() -> dict[str, str]:
    """Map lowercase CAF stem -> relative path 'animations/monster/...'."""
    out = {}
    for f in sorted(CAF_ROOT.rglob("*.caf")):
        rel = str(f.relative_to(CAF_ROOT.parents[1])).replace("\\", "/").lower()
        out.setdefault(f.stem.lower(), rel)
    return out


def build_monster_builds():
    caf_idx = build_caf_index()
    fsb_idx = index_fsb_samples(["nb3", "nby", "nb5", "electronic dragon", "shield_crab"])

    def resolve_sound_list(names: list[str], gain_mode: str):
        res = []
        for nm in names:
            key = nm.lower()
            if key not in fsb_idx:
                raise KeyError(f"Sound sample not found in FSB5 banks: {nm}")
            fsb_rel, sname = fsb_idx[key]
            if gain_mode == "nb3":
                gain = 123 if "roar" in sname else 114 if "vo_" in sname else 84 if ("gears" in sname or "walk" in sname) else 101
            elif gain_mode == "nby":
                gain = 123 if "roar" in sname else 114 if "vo_" in sname else 84 if ("gears" in sname or "walk" in sname) else 101
            else:
                if "roar" in sname or "angry" in sname or "baozha" in sname:
                    gain = 125
                elif any(x in sname for x in ("vo_", "attack", "thump", "shoot", "break")):
                    gain = 120
                elif any(x in sname for x in ("gears", "walk", "step")):
                    gain = 102
                else:
                    gain = 114
            res.append({"fsb": fsb_rel, "sample": sname, "gain": gain})
        return res

    # ---- Estrellian skeletons & animations ----
    est_skel = json.loads((ROOT / "estrellian-mod/staging/skeleton.json").read_bytes())
    est_kept = [b["name"] for b in est_skel["bones"] if "master_idx" in b]
    assert len(est_kept) == 84, len(est_kept)

    # 60 clips for em113_02, first 48 for em113_00 / em113_04
    u02_mots = json.loads((ROOT / "estrellian-mod/patch34/staging_u02/motions.json").read_bytes())["clips"]
    est_clips_60 = []
    # Exact slice overrides from mhol-estrellian/src/lib.rs comments & staging_u02
    SLICE_OVERRIDES = {
        34: [0, 52],
        36: [15, 51],
        43: [0, 122],
        44: [122, 201],
    }
    OVERLAY_BASE = {
        24: caf_idx["em013_32"],
        25: caf_idx["em013_31"],
    }
    for c in u02_mots:
        slot = c["slot"]
        stem = c["caf"].lower()
        caf_rel = caf_idx[stem]
        est_clips_60.append({
            "slot": slot,
            "name": c["name"],
            "caf": caf_rel,
            "overlay_base": OVERLAY_BASE.get(slot),
            "slice": SLICE_OVERRIDES.get(slot),
            "frames_30hz": c["frames"],
        })

    # Estrellian sound lists
    b00 = json.loads((ROOT / "estrellian-mod/staging/av/bank.json").read_bytes())
    b02 = json.loads((ROOT / "estrellian-mod/patch34/staging_u02/av/bank.json").read_bytes())
    b04 = json.loads((ROOT / "estrellian-mod/patch46/staging/bank.json").read_bytes())

    est_sounds_00 = resolve_sound_list(b00["names"], "nb3")
    est_sounds_02 = resolve_sound_list(b02["names"], "nb3")
    est_sounds_04 = resolve_sound_list(b04["names"], "nb3")

    # Estrellian draw groups (exact order matching port.rs / port_u02.rs + p49 breakable sub-groups):
    # 0=body_main, 1=stage1_armor, 2=tail_intact, 3=stage2_butterfly, 4=stage3_unleashed,
    # 5..14=10 individual flying m028 companions, 15=open_eyes, 16=closed_eyes,
    # 17=stage2_tail_intact, 18=stage3_tail_intact,
    # + breakable sub-groups:
    #   em113_00 / em113_04 (27 total): 19=head_lv1, 20=chest_body_lv1, 21=lhand_lv1, 22=rhand_lv1,
    #                                   23=tail_lv1, 24=body_lv3, 25=lhand_lv3, 26=rhand_lv3
    #   em113_02 (30 total): 19=stage1_chest, 20=head_lv1, 21=body_lv1, 22=lhand_lv1, 23=rhand_lv1,
    #                        24=tail_lv1, 25=head_lv3, 26=body_lv3, 27=lhand_lv3, 28=rhand_lv3, 29=tail_lv3
    def est_groups(is_u02: bool):
        p = "objects/characters/monster/em013/"
        p2 = "objects/characters/monster/em013_u02/"
        if is_u02:
            return {
                "body_main": [p2 + "em013_u02a.chr"],
                "stage1_armor": [p + "em013_01_add.chr"],
                "stage1_chest": [p + "em013_01_body_d.chr"],
                "tail_intact": [p + "em013_tail.chr"],
                "stage2_butterfly": [p + "em013_02_insect_a.chr", p + "em013_02_insect_b.chr", p + "em013_01_body_qi.chr"],
                "stage2_tail_intact": [p + "em013_01_tail_qi.chr"],
                "stage3_unleashed": (
                    [p2 + "em013_u02a.chr", p2 + "em013_03_add.chr",
                     p + "em013_03_body_qi.chr", p2 + "em013_03_bei_qi.chr"]
                    + [f"{p}em013_03_bei_qi{i:03d}.chr" for i in range(1, 13)]
                ),
                "stage3_tail_intact": [p + "em013_tail.chr", p + "em013_03_tail_qi.chr"],
                "tail_severed": [p + "em013_tail_s.chr", p + "em013_tail_d_s.chr"],
                "breakable_extra": [
                    {"group": 20, "files": [p2 + "em013_u02_hand_d.chr"], "stage3_glow": False},
                    {"group": 21, "files": [p + "em013_body_d.chr"], "stage3_glow": False},
                    {"group": 22, "files": [p + "em013_01_lefthand_d.chr"], "stage3_glow": False},
                    {"group": 23, "files": [p + "em013_01_righthand_d.chr"], "stage3_glow": False},
                    {"group": 24, "files": [p + "em013_tail_d.chr"], "stage3_glow": False},
                    {"group": 25, "files": [p2 + "em013_u02_hand_d.chr"], "stage3_glow": True},
                    {"group": 26, "files": [p2 + "em013_03_body_d.chr", p + "em013_01_body_d.chr"], "stage3_glow": True},
                    {"group": 27, "files": [p + "em013_03_lefthand_d.chr"], "stage3_glow": True},
                    {"group": 28, "files": [p + "em013_03_righthand_d.chr"], "stage3_glow": True},
                    {"group": 29, "files": [p + "em013_tail_d.chr"], "stage3_glow": True},
                ],
            }
        return {
            "body_main": [p + "em013a.chr"],
            "stage1_armor": [p + "em013_01_add.chr"],
            "stage1_chest": [],
            "tail_intact": [p + "em013_tail.chr"],
            "stage2_butterfly": [p + "em013_02_insect_a.chr", p + "em013_02_insect_b.chr", p + "em013_01_body_qi.chr"],
            "stage2_tail_intact": [p + "em013_01_tail_qi.chr"],
            "stage3_unleashed": (
                [p + "em013_03_add.chr", p + "em013_03_body_qi.chr", p + "em013_03_bei_qi.chr"]
                + [f"{p}em013_03_bei_qi{i:03d}.chr" for i in range(1, 13)]
            ),
            "stage3_tail_intact": [p + "em013_03_tail_qi.chr"],
            "tail_severed": [p + "em013_tail_s.chr", p + "em013_tail_d_s.chr"],
            "breakable_extra": [
                {"group": 19, "files": [p + "em013_hand_d.chr"], "stage3_glow": False},
                {"group": 20, "files": [p + "em013_01_body_d.chr", p + "em013_body_d.chr"], "stage3_glow": False},
                {"group": 21, "files": [p + "em013_01_lefthand_d.chr"], "stage3_glow": False},
                {"group": 22, "files": [p + "em013_01_righthand_d.chr"], "stage3_glow": False},
                {"group": 23, "files": [p + "em013_tail_d.chr"], "stage3_glow": False},
                {"group": 24, "files": [p + "em013_03_body_d.chr"], "stage3_glow": False},
                {"group": 25, "files": [p + "em013_03_lefthand_d.chr"], "stage3_glow": False},
                {"group": 26, "files": [p + "em013_03_righthand_d.chr"], "stage3_glow": False},
            ],
        }

    def est_textures(variant: int):
        # variant: 0=em113_00, 2=em113_02, 4=em113_04
        if variant == 0:
            return [
                {"slot": 0, "dds": "objects/characters/monster/em013/em013_eye_diff.dds", "cutout": False},
                {"slot": 1, "dds": "objects/characters/monster/em013/em013_body_diff.dds", "glow": "objects/characters/monster/em013/m013_glow.dds", "glow_div": 4, "cutout": False},
                {"slot": 2, "dds": "objects/characters/monster/em013/em013_bei_diff.dds", "cutout": False},
                {"slot": 3, "dds": "objects/characters/monster/em013/em013_head_diff.dds", "glow": "objects/characters/monster/em013/m013_glow.dds", "glow_div": 4, "cutout": False},
                {"slot": 4, "dds": "objects/characters/monster/em013_u01/em013_hair_diff.dds", "cutout": True},
                {"slot": 5, "dds": "objects/characters/monster/em013/em013_insect_diff.dds", "cutout": True},
                {"slot": 6, "dds": "objects/characters/monster/em013_u01/em013_hair_diff.dds", "cutout": True, "wing_glow": True},
                {"slot": 7, "dds": "objects/characters/monster/m028/m028_diff.dds", "glow": "objects/characters/monster/m028/m028_glow.dds", "glow_div": 2, "cutout": True},
                {"slot": 8, "dds": "", "closed_eye": True, "cutout": False},
            ]
        elif variant == 4:
            return [
                {"slot": 0, "dds": "objects/characters/monster/em013_u01/em013_eye_diff.dds", "cutout": False},
                {"slot": 1, "dds": "objects/characters/monster/em013_u01/em013_body_diff.dds", "cutout": False},
                {"slot": 2, "dds": "objects/characters/monster/em013_u01/em013_bei_diff.dds", "cutout": False},
                {"slot": 3, "dds": "objects/characters/monster/em013_u01/em013_head_diff.dds", "cutout": False},
                {"slot": 4, "dds": "objects/characters/monster/em013_u01/em013_u01_hair_diff.dds", "cutout": True},
                {"slot": 5, "dds": "objects/characters/monster/em013_u01/em013_u01_insect_diff.dds", "cutout": True},
                {"slot": 6, "dds": "objects/characters/monster/em013_u01/em013_u01_hair_diff.dds", "cutout": True, "wing_glow": True},
                {"slot": 7, "dds": "objects/characters/monster/m028_u01/m028_u01_diff.dds", "glow": "objects/characters/monster/m028_u01/m028_u01_glow.dds", "glow_div": 2, "cutout": True},
                {"slot": 8, "dds": "", "closed_eye": True, "cutout": False},
            ]
        else:
            return [
                {"slot": 0, "dds": "objects/characters/monster/em013_u02/em013_u02_eye_diff.dds", "cutout": False},
                {"slot": 1, "dds": "objects/characters/monster/em013_u02/em013_u02_body_diff.dds", "glow": "objects/characters/monster/em013_u02/em013_u02_glow.dds", "glow_div": 4, "cutout": False},
                {"slot": 2, "dds": "objects/characters/monster/em013_u02/em013_u02_bei_diff.dds", "cutout": False},
                {"slot": 3, "dds": "objects/characters/monster/em013_u02/em013_u02_head_diff.dds", "glow": "objects/characters/monster/em013_u02/em013_u02_glow.dds", "glow_div": 4, "cutout": False},
                {"slot": 4, "dds": "objects/characters/monster/em013_u02/em013_u02_hair_diff.dds", "cutout": True},
                {"slot": 5, "dds": "objects/characters/monster/em013_u02/em013_u02_insect_diff.dds", "cutout": True},
                {"slot": 6, "dds": "objects/characters/monster/em013_u02/em013_u02_hair_diff.dds", "cutout": True, "wing_glow": True},
                {"slot": 7, "dds": "objects/characters/monster/m028_u02/m028_u02_diff.dds", "glow": "objects/characters/monster/m028/m028_glow.dds", "glow_div": 3, "cutout": True},
                {"slot": 8, "dds": "", "closed_eye": True, "cutout": False},
                {"slot": 9, "dds": "objects/characters/monster/em013_u02/em013_u02_body_diff.dds", "glow": "objects/characters/monster/em013_u02/em013_u02_glow.dds", "glow_div": 2, "cutout": False},
                {"slot": 10, "dds": "objects/characters/monster/em013_u02/em013_u02_head_diff.dds", "glow": "objects/characters/monster/em013_u02/em013_u02_glow.dds", "glow_div": 2, "cutout": False},
            ]

    # Butterfly standalone companion clips (EXACT 15-slot layout from patch22/extract_flight.py + arbiter.rs!)
    # Note: slot 4 is procedural 38f FLINCH synthesized directly in build_butterfly_lmt().
    m028_clips = [
        {"slot": 0,  "name": "fly",           "caf": caf_idx["m028_fly"]},
        {"slot": 1,  "name": "sprint",        "caf": caf_idx["m028_sprint_c"]},
        {"slot": 2,  "name": "flytosprit",    "caf": caf_idx["m028_flytosprit"]},
        {"slot": 3,  "name": "attack_fwd",    "caf": caf_idx["m028_attack"]},
        {"slot": 5,  "name": "sprittofly",    "caf": caf_idx["m028_sprittofly"]},
        {"slot": 6,  "name": "hatch",         "caf": caf_idx["m028_start"]},
        {"slot": 7,  "name": "attack_down",   "caf": caf_idx["m028_attack_down"]},
        {"slot": 8,  "name": "attack_left",   "caf": caf_idx["m028_attack_left"]},
        {"slot": 9,  "name": "strike_a",      "caf": caf_idx["m028_strike"]},
        {"slot": 10, "name": "strike_b",      "caf": caf_idx["m028_strike_b"]},
        {"slot": 11, "name": "strike_c",      "caf": caf_idx["m028_strike_c"]},
        {"slot": 12, "name": "strike_circle", "caf": caf_idx["m028_strike_circle"]},
        {"slot": 13, "name": "submerge_in",   "caf": caf_idx["m028_intoground_start"]},
        {"slot": 14, "name": "submerge_out",  "caf": caf_idx["m028_outground_start"]},
    ]

    # ---- Beetles (em149_00 / em149_01) ----
    nby_mots = json.loads((ROOT / "em049-mod/staging/motions.json").read_bytes())["clips"]
    nby_raw_clips = []
    nby_cut_clips = []
    # Parse em049skill & em049_u01skill sequence tables for exact StartAtTime / EndTime of cuts 114..145
    seq_dir = XML / "libs/sequencegroup"
    nby_seq_tables = [
        {e.get("Name"): list(e.iter("Animation")) for e in ET.parse(seq_dir / f"{nm}.xml").iter("Sequence")}
        for nm in ("em049skill", "em049_u01skill")
    ]
    NBY_CUTS = [
        (0, "QuickAttack_StartA", 0, None, None),
        (0, "QuickAttack_StartA", 1, None, None),
        (0, "QuickAttack_EndA", 0, None, None),
        (0, "QuickAttack_EndA", 1, None, None),
        (1, "ChargeDive_Step1_L", 0, None, None),
        (1, "ChargeDive_Step2_L", 0, None, None),
        (1, "ChargeDive_Step1_R", 0, None, None),
        (1, "ChargeDive_Step2_R", 0, None, None),
        (1, "ChargeDive_Step3", 0, 326.0, None),
        (1, "Dive_End", 0, None, 96.0),
        (1, "AirSlash_Step1", 0, None, None),
        (1, "AirSlash_Step2", 0, None, None),
        (1, "AirSlash_Step3", 0, 326.0, None),
        (1, "AirSlash_Step4", 0, None, 326.0),
        (1, "AirSlash_Step4", 1, 326.0, 96.0),
        (1, "TrapJump_Start", 0, None, None),
        (1, "TrapJump_End", 0, None, 96.0),
        (0, "SlashAround_A2", 0, None, None),
        (0, "SlashAround_A2", 1, None, None),
        (0, "SlashAround_A2", 2, None, 326.0),
        (0, "TwinRoulette_L2A", 0, None, 326.0),
        (0, "TwinRoulette_L2A", 1, 326.0, None),
        (1, "Funnel_Step1", 0, None, None),
        (1, "Funnel_Step2", 0, None, None),
        (1, "Funnel_Step2", 1, None, None),
        (1, "Funnel_Step3", 0, None, 96.0),
        (1, "DrillDash_Start", 0, None, None),
        (1, "DrillDash_Start_2", 0, None, None),
        (1, "DrillDash_Start_3", 0, None, 161.0),
        (0, "ThunderTail", 0, None, None),
        (0, "ThunderTail", 1, None, None),
        (0, "ThunderTail", 2, None, 96.0),
    ]
    for c in nby_mots[:114]:
        key = c["key"]
        caf_stem = next(
            (s for s in (f"em049_{key}_anim", f"em049_{key}", f"{key}_anim", key) if s in caf_idx),
            None,
        )
        assert caf_stem is not None, f"Missing nby CAF for key={key}"
        nby_raw_clips.append({
            "slot": c["slot"],
            "key": key,
            "caf": caf_idx[caf_stem],
        })
    for idx_cut, (kind_i, sname, node_i, y0, y1) in enumerate(NBY_CUTS):
        a = nby_seq_tables[kind_i]["Attack_" + sname][node_i]
        src_key = a.get("AnimationName").lower().replace("em049_", "").removesuffix("_anim")
        nby_cut_clips.append({
            "slot": 114 + idx_cut,
            "key": f"{sname}_{node_i}",
            "source_key": src_key,
            "start_frac": float(a.get("StartAtTime")),
            "end_frac": float(a.get("EndTime")),
            "y0": y0,
            "y1": y1,
        })

    nby_sound_raw = json.loads((ROOT / "em049-mod/staging/se/sounds.json").read_bytes())
    nby_sound_names = [
        ("NBY_" + s if i < 21 else s) for i, s in enumerate(nby_sound_raw)
    ]
    nby_sounds = resolve_sound_list(nby_sound_names, "nby")

    # Body light parameters for em049 & em049_u01 (exact values from body_light.py)
    nby_body_light = {}
    for i, tag in enumerate(("em049", "em049_u01")):
        states = []
        for state in (0, 1):
            p = f"objects/characters/monster/{tag}/{tag}" + ("_d1" if state else "")
            mtl = ET.parse(XML / (p + ".mtl.xml"))
            body, wing, _outer = mtl.findall(".//Material")
            uv = body.find('.//Texture[@Map="Custom"]/TexMod')
            states.append({
                "diffuse": norm_rel(str((RAW / body.find('.//Texture[@Map="Diffuse"]').get("File")).with_suffix(".dds"))),
                "spec": norm_rel(str((RAW / body.find('.//Texture[@Map="Specular"]').get("File")).with_suffix(".dds"))),
                "custom": norm_rel(str((RAW / body.find('.//Texture[@Map="Custom"]').get("File")).with_suffix(".dds"))),
                "tile_u": float(uv.get("TileU")),
                "tile_v": float(uv.get("TileV")),
                "body_emissive": [float(x) for x in body.get("Emissive").split(",")],
                "wing_emissive": [float(x) for x in wing.get("Emissive").split(",")],
                "body_glow": float(body.get("GlowAmount")),
                "wing_glow": float(wing.get("GlowAmount")),
            })
        nby_body_light[tag] = states

    # ---- Aoi Hermitaur (em151_02) ----
    kdx_mots = json.loads((ROOT / "mhol-crabs-p06/staging/em151_02/motions.json").read_bytes())["clips"]
    kdx_raw_keys = sorted({p["key"] for c in kdx_mots for p in c["parts"]})
    kdx_raw_cafs = {k: caf_idx[k.lower()] for k in kdx_raw_keys}
    kdx_clips = []
    for c in kdx_mots:
        kdx_clips.append({
            "slot": c["slot"],
            "key": c["key"],
            "sequence": c["sequence"],
            "warning": c.get("warning", 0),
            "frames": c["frames"],
            "seconds": c["seconds"],
            "parts": [
                {
                    "key": p["key"],
                    "start": p["start"],
                    "stop": p["stop"],
                    "speed": p["speed"],
                    "at": p["at"],
                    "until": p["until"],
                    "from": p["from"],
                    "transition": p["transition"],
                }
                for p in c["parts"]
            ],
        })

    # Aoi Hermitaur mesh groups & textures from staging/em151_02
    kdx_groups_meta = json.loads((ROOT / "mhol-crabs-p06/staging/em151_02/groups.json").read_bytes())
    kdx_texs_raw = json.loads((ROOT / "mhol-crabs-p06/staging/em151_02/textures.json").read_bytes())
    kdx_styles = json.loads((ROOT / "mhol-crabs-p06/staging/em151_02/tex_styles.json").read_bytes())
    kdx_texs = [
        {"dds": norm_rel(p), "style": st}
        for p, st in zip(kdx_texs_raw, kdx_styles)
    ]
    # Exact mesh chr paths for em151_02 (first 7 non-gold base groups from body.py)
    kdx_audit_meshes = []
    with (ROOT / "mhol_crabs_audit/mesh.csv").open(encoding="utf-8-sig") as f:
        for r in csv.DictReader(f):
            if r["species"] == "em010_u01" and "arrow" not in r["path"].lower():
                mtl = ET.parse(XML / (r["material"] + ".mtl.xml")).findall("./SubMaterials/Material")
                sub_mats = []
                for m in mtl:
                    d_el = m.find('./Textures/Texture[@Map="Diffuse"]')
                    sub_mats.append(norm_rel(str((RAW / d_el.get("File")).with_suffix(".dds"))) if d_el is not None else "")
                kdx_audit_meshes.append({
                    "name": pathlib.Path(r["path"]).stem,
                    "chr": norm_rel(r["path"]),
                    "sub_mats": sub_mats,
                })
    assert len(kdx_audit_meshes) == 7, len(kdx_audit_meshes)

    kdx_sounds_raw = json.loads((ROOT / "mhol-crabs-p06/staging/em151_02/sounds.json").read_bytes())
    kdx_sounds = []
    for fsb_rel, sname in kdx_sounds_raw:
        s = sname.lower()
        if "roar" in s or "angry" in s or "baozha" in s:
            gain = 125
        elif any(x in s for x in ("vo_", "attack", "thump", "shoot", "break")):
            gain = 120
        elif any(x in s for x in ("gears", "walk", "step")):
            gain = 102
        else:
            gain = 114
        kdx_sounds.append({"fsb": fsb_rel.lower(), "sample": s, "gain": gain})

    monsters = {
        "em113_00": {
            "module": "mhol-estrellian",
            "family": "estrellian",
            "variant": 0,
            "skeleton_chr": "objects/characters/monster/em013/em013_skeleton.chr",
            "kept_bones": est_kept,
            "scale": 0.7,
            "m028_chr": "objects/characters/monster/m028/m028.chr",
            "m028_fly_caf": caf_idx["m028_fly"],
            "m028_ratio": 0.5 / 0.7,
            "groups": est_groups(False),
            "textures": est_textures(0),
            "icon_png": "libs/ui/flashassets/images/illustratebook/monstericon/60130_xinglong.png",
            "clips": est_clips_60[:48],
            "sound_path": r"sound\se\em\em113_00\snd_em113_00",
            "sounds": est_sounds_00,
            "fx_bank": "em113_00",
            "pel_path": r"effect\pel\em\em113_00u",
            "fx_dir": r"effect\em\em113_00",
        },
        "em113_01": {
            "module": "mhol-estrellian",
            "family": "butterfly",
            "variant": 1,
            "chr": "objects/characters/monster/m028/m028.chr",
            "dds": "objects/characters/monster/m028/m028_diff.dds",
            "glow": "objects/characters/monster/m028/m028_glow.dds",
            "clips": m028_clips,
        },
        "em113_02": {
            "module": "mhol-estrellian",
            "family": "estrellian",
            "variant": 2,
            "skeleton_chr": "objects/characters/monster/em013/em013_skeleton.chr",
            "kept_bones": est_kept,
            "scale": 0.77,
            "m028_chr": "objects/characters/monster/m028/m028.chr",
            "m028_fly_caf": caf_idx["m028_fly"],
            "m028_ratio": 0.5 / 0.77,
            "groups": est_groups(True),
            "textures": est_textures(2),
            "icon_png": "libs/ui/flashassets/images/battlegroundicon/60134.png",
            "clips": est_clips_60,
            "sound_path": r"sound\se\em\em113_02\snd_em113_02",
            "sounds": est_sounds_02,
            "fx_bank": "em113_02",
            "pel_path": r"effect\pel\em\em113_02u",
            "fx_dir": r"effect\em\em113_02",
        },
        "em113_03": {
            "module": "mhol-estrellian",
            "family": "butterfly",
            "variant": 3,
            "chr": "objects/characters/monster/m028/m028.chr",
            "dds": "objects/characters/monster/m028_u02/m028_u02_diff.dds",
            "glow": None,
            "clips": m028_clips,
        },
        "em113_04": {
            "module": "mhol-estrellian",
            "family": "estrellian",
            "variant": 4,
            "skeleton_chr": "objects/characters/monster/em013/em013_skeleton.chr",
            "kept_bones": est_kept,
            "scale": 0.7,
            "m028_chr": "objects/characters/monster/m028/m028.chr",
            "m028_fly_caf": caf_idx["m028_fly"],
            "m028_ratio": 0.5 / 0.7,
            "groups": est_groups(False),
            "textures": est_textures(4),
            "icon_png": "libs/ui/flashassets/images/battlegroundicon/60131.png",
            "clips": est_clips_60[:48],
            "sound_path": r"sound\se\em\em113_00\snd_em113_00",
            "sounds": est_sounds_04,
            "fx_bank": "em113_04",
            "pel_path": r"effect\pel\em\em113_04u",
            "fx_dir": r"effect\em\em113_04",
        },
        "em113_05": {
            "module": "mhol-estrellian",
            "family": "butterfly",
            "variant": 5,
            "chr": "objects/characters/monster/m028/m028.chr",
            "dds": "objects/characters/monster/m028_u01/m028_u01_diff.dds",
            "glow": "objects/characters/monster/m028_u01/m028_u01_glow.dds",
            "clips": m028_clips,
        },
        "em149_00": {
            "module": "mhol-beetles",
            "family": "beetle",
            "variant": 0,
            "skeleton_chr": "objects/characters/monster/em049/em049_skeleton.chr",
            "group_chrs": [
                "objects/characters/monster/em049/em049.chr",
                "objects/characters/monster/em049/em049_01.chr",
                "objects/characters/monster/em049/em049_01_d1.chr",
                "objects/characters/monster/em049/em049_d1.chr",
                "objects/characters/monster/em049/em049_d2.chr",
                "objects/characters/monster/em049/em049_02.chr",
                "objects/characters/monster/em049/em049_03.chr",
            ],
            "body_light": nby_body_light["em049"],
            "spec_dds": "objects/characters/monster/em049/em049_spec.dds",
            "icon_png": "libs/ui/flashassets/images/battlegroundicon/60490.png",
            "raw_clips": nby_raw_clips,
            "cut_clips": nby_cut_clips,
            "wings_open_caf": next(caf_idx[s] for s in ("em049_wings_open_anim", "em049_wings_open", "wings_open") if s in caf_idx),
            "wings_close_caf": next(caf_idx[s] for s in ("em049_wings_open_close_anim", "em049_wings_open_close", "wings_open_close") if s in caf_idx),
            "wings_opening_caf": next(caf_idx[s] for s in ("em049_wings_close_open_anim", "em049_wings_close_open", "wings_close_open") if s in caf_idx),
            "sound_path": r"sound\se\em\em149_00\snd_em149_00",
            "sounds": nby_sounds,
            "fx_bank": "em149",
            "pel_path": r"effect\pel\em\em149_00u",
            "fx_dir": r"effect\em\em149_00",
        },
        "em149_01": {
            "module": "mhol-beetles",
            "family": "beetle",
            "variant": 1,
            "skeleton_chr": "objects/characters/monster/em049/em049_skeleton.chr",
            "group_chrs": [
                "objects/characters/monster/em049/em049.chr",
                "objects/characters/monster/em049/em049_01.chr",
                "objects/characters/monster/em049/em049_01_d1.chr",
                "objects/characters/monster/em049/em049_d1.chr",
                "objects/characters/monster/em049/em049_d2.chr",
                "objects/characters/monster/em049/em049_02.chr",
                "objects/characters/monster/em049/em049_03.chr",
            ],
            "body_light": nby_body_light["em049_u01"],
            "spec_dds": "objects/characters/monster/em049_u01/em049_u01_spec.dds",
            "icon_png": "libs/ui/flashassets/images/battlegroundicon/60491.png",
            "raw_clips": nby_raw_clips,
            "cut_clips": nby_cut_clips,
            "wings_open_caf": next(caf_idx[s] for s in ("em049_wings_open_anim", "em049_wings_open", "wings_open") if s in caf_idx),
            "wings_close_caf": next(caf_idx[s] for s in ("em049_wings_open_close_anim", "em049_wings_open_close", "wings_open_close") if s in caf_idx),
            "wings_opening_caf": next(caf_idx[s] for s in ("em049_wings_close_open_anim", "em049_wings_close_open", "wings_close_open") if s in caf_idx),
            "sound_path": r"sound\se\em\em149_01\snd_em149_01",
            "sounds": nby_sounds,
            "fx_bank": "em149",
            "pel_path": r"effect\pel\em\em149_01u",
            "fx_dir": r"effect\em\em149_01",
        },
        "em151_02": {
            "module": "mhol-aoi-hermitaur",
            "family": "crab",
            "variant": 2,
            "skeleton_chr": "objects/characters/monster/em010_u02/em010_u02.chr",
            "mesh_parts": kdx_audit_meshes,
            "textures": kdx_texs,
            "icon_png": "libs/ui/flashassets/images/battlegroundicon/60102.png",
            "raw_cafs": kdx_raw_cafs,
            "clips": kdx_clips,
            "sound_path": r"sound\se\em\em151_02\snd_em151_02",
            "sounds": kdx_sounds,
            "fx_bank": "em151_02",
            "pel_path": r"effect\pel\em\em151_02u",
            "fx_dir": r"effect\em\em151_02",
        },
    }

    # Verify icons exist in RAW (some battlegroundicons may have alternate paths)
    for stem, m in monsters.items():
        ic = m.get("icon_png")
        if ic and not (RAW / ic).is_file():
            # Fallback search in battlegroundicon / illustratebook
            code = pathlib.Path(ic).stem.split("_")[0]
            hits = list((RAW / "libs/ui/flashassets/images").rglob(f"*{code}*.png"))
            assert hits, f"Missing icon for {stem}: {ic}"
            m["icon_png"] = norm_rel(str(hits[0]))
            print(f"   icon fallback {stem} -> {m['icon_png']}")

    raw_json = json.dumps(monsters, separators=(",", ":")).encode("utf-8")
    z = zlib.compress(raw_json, 9)
    (RECIPES / "monster_builds.json.z").write_bytes(z)
    print(f"[2/4] monster_builds.json.z: {len(monsters)} monsters, raw={len(raw_json)}B -> zlib={len(z)}B")


def load_particle_geo_map() -> dict[tuple[str, int], str]:
    """Map (particle_name_lower, params_index) -> Geometry .cgf relative path across all particle XML libs."""
    out = {}
    pdir = XML / "libs/particles"
    for xf in sorted(pdir.glob("*.xml")):
        try:
            root = ET.parse(xf).getroot()
        except Exception:
            continue
        for p in root.findall("Particles"):
            pname = (p.get("Name") or "").lower()
            for idx, node in enumerate(p.iter("Params")):
                geo = (node.attrib.get("Geometry") or "").strip()
                if geo:
                    out[(pname, idx)] = geo.replace("\\", "/").lower()
    return out


def clean_layer(l: dict, geo_ref: dict | None) -> dict:
    """Emit a pure-numeric FX layer with relative .ifs texture path & zero embedded geometry vertices."""
    f = l.get("file", "")
    f_rel = norm_rel(f) if f else ""
    out = {
        "source": l.get("source", ""),
        "additive": bool(l.get("additive", False)),
        "file": f_rel,
        "offset": l["offset"],
        "angles": l["angles"],
        "life": int(l["life"]),
        "rise": l.get("rise", []),
        "spin": float(l.get("spin", 0.0)),
        "rotation": l.get("rotation", [0.0, 0.0, 0.0]),
        "random": l.get("random", [0.0, 0.0, 0.0]),
        "scales": l.get("scales", []),
        "bursts": int(l.get("bursts", 0)),
        "interval": int(l.get("interval", 0)),
        "scroll": l.get("scroll", [0.0, 0.0]),
        "wrap": bool(l.get("wrap", False)),
        "fps": float(l.get("fps", 0.0)),
        "cycle": bool(l.get("cycle", False)),
        "delay": int(l.get("delay", 0)),
        "count": int(l.get("count", 1)),
        "spread": float(l.get("spread", 0.0)),
        "spread_axes": l.get("spread_axes"),
        "terrain": bool(l.get("terrain", False)),
        "grid": l["grid"],
        "uv_step": int(l.get("uv_step", 0)),
        "crystal_grade": bool(l.get("crystal_grade", False)),
        "keys": l["keys"],
        "geo_ref": geo_ref,
    }
    return out


def build_fx_builds():
    pgeo = load_particle_geo_map()

    def convert_est_bank(layers_in: list[dict], label: str) -> list[dict]:
        out = []
        nova_idx = 0
        for l in layers_in:
            geo_ref = None
            if l.get("geometry"):
                src = l.get("source", "").lower()
                idx = int(l.get("index", 0))
                if src in ("em013_02_insect", "em013_03_bei_qi"):
                    geo_ref = {"kind": "wing_light", "group": 3 if src == "em013_02_insect" else 4, "material": idx}
                elif src == "nb3flyblade":
                    geo_ref = {
                        "kind": "cgf",
                        "path": "objects/characters/monster/em013/em013_insect.cgf",
                        "scale": 1.0,
                        "center_xyz": False,
                        "double_sided": False,
                    }
                elif src == "buf.howlm_em048" and idx == 3:
                    geo_ref = {"kind": "proc_howl_wavefront"}
                elif src == "gu.blow_mantle":
                    geo_ref = {"kind": "proc_blow_mantle", "group": idx}
                elif src == "gu.m028.tail_214":
                    geo_ref = {"kind": "proc_tail_214"}
                elif src == "gu.nova.boundary":
                    geo_ref = {"kind": "proc_nova_boundary", "group": nova_idx}
                    nova_idx += 1
                elif (src, idx) in pgeo:
                    geo_ref = {"kind": "cgf", "path": pgeo[(src, idx)], "scale": 1.0, "center_xyz": False, "double_sided": False}
                else:
                    short = src.split(".", 1)[-1]
                    if (short, idx) in pgeo:
                        geo_ref = {"kind": "cgf", "path": pgeo[(short, idx)], "scale": 1.0, "center_xyz": False, "double_sided": False}
                    else:
                        cand = next((v for (k, _), v in pgeo.items() if k == src or k == short), None)
                        if cand:
                            geo_ref = {"kind": "cgf", "path": cand, "scale": 1.0, "center_xyz": False, "double_sided": False}
                        else:
                            raise RuntimeError(f"Unresolved geo for ({src}, {idx}) in {label}")
            out.append(clean_layer(l, geo_ref))
        return out

    # 1. Estrellian banks (em113_00, em113_02, em113_04)
    # em113_00 staging/av/bank.json had 1 extra ring layer at idx 103 (prj.fly_attack_m028 idx=6) that
    # was removed in shipped builds (124 layers total matching port.rs::FX_ROUTES & em113_04), and
    # impact_ring at idx 112 (PEL 115) was tuned to ring002_diff.dds life=22 (same as patch46 bank[112]).
    b00_layers = json.loads((ROOT / "estrellian-mod/staging/av/bank.json").read_bytes())["layers"]
    b04_layers = json.loads((ROOT / "estrellian-mod/patch46/staging/bank.json").read_bytes())["layers"]
    b02_layers = json.loads((ROOT / "estrellian-mod/patch34/staging_u02/av/bank.json").read_bytes())["layers"]
    if len(b00_layers) == 125 and b00_layers[103].get("source") == "prj.fly_attack_m028" and b00_layers[103].get("index") == 6:
        b00_layers = b00_layers[:103] + b00_layers[104:]
    assert len(b00_layers) == 124, len(b00_layers)
    b00_layers[112] = b04_layers[112]
    fx_em113_00 = convert_est_bank(b00_layers, "em113_00")
    fx_em113_02 = convert_est_bank(b02_layers, "em113_02")
    fx_em113_04 = convert_est_bank(b04_layers, "em113_04")

    # 2. Beetles (em149 + em149_fx): generate cleanly by running em049-mod/effects.py in memory or reading its output
    # Run em049-mod/effects.py into a temporary staging dir or import with monkeypatched write()!
    sys.path.insert(0, str(ROOT / "em049-mod"))
    import importlib
    nby_fx_captured = {}
    import common as nby_common
    orig_write = nby_common.write
    orig_save = nby_common.save
    import copy
    def cap_write(p, obj):
        if str(p).endswith("fx.json"):
            nby_fx_captured[pathlib.Path(p).name] = copy.deepcopy(obj)
    def cap_save(p, data):
        pass
    nby_common.write = cap_write
    nby_common.save = cap_save
    try:
        import effects as nby_effects
        nby_effects.write = cap_write
        nby_effects.save = cap_save
        # Capture exact geo path by wrapping nby_effects.layer!
        orig_layer = nby_effects.layer
        def wrap_layer(*args, **kwargs):
            res = orig_layer(*args, **kwargs)
            if res is not None and res.get("geometry") is not None:
                # detail list is args[8]; last entry has geometry path
                detail = args[8]
                if detail and detail[-1].get("geometry"):
                    res["_geo_path"] = detail[-1]["geometry"].replace("\\", "/").lower()
            return res
        nby_effects.layer = wrap_layer
        nby_effects.build()
    finally:
        nby_common.write = orig_write
        nby_common.save = orig_save

    def convert_nby_bank(bank_obj: dict) -> list[dict]:
        out = []
        for l in bank_obj["layers"]:
            geo_ref = None
            if l.get("geometry") is not None:
                gp = l.get("_geo_path")
                if not gp:
                    src = l.get("source", "").lower().split(".", 1)[-1]
                    idx = int(l.get("index", 0))
                    gp = pgeo.get((src, idx))
                if gp:
                    geo_ref = {"kind": "cgf", "path": gp, "scale": 1.0, "center_xyz": False, "double_sided": False}
            out.append(clean_layer(l, geo_ref))
        return out

    # Load the final 1008-layer twin_storm fx.json matching storm_routes.bin (109 routes / 1008 layers),
    # enriching geometry paths from nby_effects's captured 956 layers + particle XML map!
    geo_by_src_idx = {}
    for l in nby_fx_captured["fx.json"]["layers"]:
        if l.get("_geo_path"):
            geo_by_src_idx[(l.get("source", "").lower(), int(l.get("index", 0)))] = l["_geo_path"]
    twin_storm_fx = json.loads((ROOT / "em049-mod/fx-player/twin_storm/staging/fx.json").read_bytes())
    for l in twin_storm_fx["layers"]:
        if l.get("geometry") is not None and "_geo_path" not in l:
            k = (l.get("source", "").lower(), int(l.get("index", 0)))
            if k in geo_by_src_idx:
                l["_geo_path"] = geo_by_src_idx[k]

    fx_em149 = convert_nby_bank(twin_storm_fx)
    fx_em149_gear = convert_nby_bank(nby_fx_captured["gear_fx.json"])

    # 3. Aoi Hermitaur (em151_02): only 23 layers, geo is crystal CGF
    kdx_raw = json.loads((ROOT / "mhol-crabs-p06/staging/em151_02/fx.json").read_bytes())
    fx_em151_02 = []
    for l in kdx_raw:
        geo_ref = None
        if l.get("geometry"):
            geo_ref = {
                "kind": "cgf",
                "path": "objects/fx/earth/shuijing_em010u02_1.cgf",
                "scale": 335.0,
                "center_xyz": True,
                "double_sided": False,
            }
        fx_em151_02.append(clean_layer(l, geo_ref))

    banks = {
        "em113_00": fx_em113_00,
        "em113_02": fx_em113_02,
        "em113_04": fx_em113_04,
        "em149": fx_em149,
        "em149_fx": fx_em149_gear,
        "em151_02": fx_em151_02,
    }
    raw_json = json.dumps(banks, separators=(",", ":")).encode("utf-8")
    assert b"D:\\" not in raw_json and b"d:\\" not in raw_json, "Absolute path leaked into fx_builds!"
    z = zlib.compress(raw_json, 9)
    (RECIPES / "fx_builds.json.z").write_bytes(z)
    print(f"[3/4] fx_builds.json.z: counts={ {k: len(v) for k, v in banks.items()} }, "
          f"raw={len(raw_json)}B -> zlib={len(z)}B")


def load_avatar_catalogs():
    weap, arm = {}, {}
    for pre in ("", "亚种"):
        for kind, dst in (("武器", weap), ("防具", arm)):
            fn = TABLES / f"avatardisplayinfo_{pre}怪物{kind}模型ID.csv"
            if fn.is_file():
                with fn.open(encoding="utf-8-sig") as f:
                    for r in csv.DictReader(f):
                        dst[r["avatarid"]] = r
    return weap, arm


def resolve_chr_and_hfur(rel_path: str) -> tuple[str, list[dict]]:
    """Resolve .chr or .cdf (including RopeEntAttach hfur attachments) to relative client paths."""
    p = RAW / rel_path
    hfur = []
    if p.suffix.lower() == ".cdf":
        cdf_xml = ET.parse(XML / (str(p.relative_to(RAW)) + ".xml")).getroot()
        base_chr = cdf_xml.find("Model").get("File")
        for ra in cdf_xml.findall(".//RopeEntAttach"):
            bind_rel = ra.get("Binding", "")
            if bind_rel:
                hfur_xml = ET.parse(XML / (bind_rel + ".xml")).getroot()
                hfur_chr = hfur_xml.find("Model").get("File")
                hfur.append({
                    "bone": ra.get("BoneName", "Bip01 Head"),
                    "chr": norm_rel(hfur_chr),
                })
        return norm_rel(base_chr), hfur
    return norm_rel(rel_path), []


def resolve_mtl_mats(entry: dict) -> list[dict | None]:
    path = XML / (entry["texture"] + ".xml")
    node = ET.parse(path).getroot()
    mats = []
    for mat in (node.findall("SubMaterials/Material") or [node]):
        tex = mat.find(".//Texture[@Map='Diffuse']")
        if tex is None:
            mats.append(None)
            continue
        f_rel = tex.get("File")
        image = (RAW / f_rel).with_suffix(".dds")
        assert image.is_file(), f"Missing gear DDS: {image}"
        alpha_test = float(mat.get("AlphaTest", "0"))
        is_skin = (
            "f_body_diff" in f_rel.lower()
            or "m_body_diff" in f_rel.lower()
            or mat.get("Name", "").lower() == "skin"
        )
        mats.append({
            "dds": norm_rel(str(image)),
            "cutout": alpha_test > 0.0,
            "alpha_test": alpha_test,
            "skin": is_skin,
        })
    return mats


def make_gear_pack(module: str, archive: str, rig_arc: str, w: int | None, entry: dict):
    mats = resolve_mtl_mats(entry)
    models = []
    if w is not None:
        srcs = [(False, entry["modelfile1"])]
        if w == 7:
            srcs.append((True, entry["modelfile2"]))
        src_specs = []
        for sub, rp in srcs:
            chr_p, hfur = resolve_chr_and_hfur(rp)
            src_specs.append({"sub": sub, "chr": chr_p, "hfur": hfur})
        models.append({
            "key": archive + r"\main",
            "rig_arc": rig_arc,
            "rig_sub": False,
            "weapon_kind": w,
            "sources": src_specs,
            "materials": mats,
        })
        if w in (1, 3, 9, 10, 11):
            chr_p, hfur = resolve_chr_and_hfur(entry["modelfile2"])
            models.append({
                "key": archive + r"\sub",
                "rig_arc": rig_arc,
                "rig_sub": True,
                "weapon_kind": w,
                "sources": [{"sub": True, "chr": chr_p, "hfur": hfur}],
                "materials": mats,
            })
    else:
        chr_p, hfur = resolve_chr_and_hfur(entry["modelfile1"])
        models.append({
            "key": archive,
            "rig_arc": rig_arc,
            "rig_sub": False,
            "weapon_kind": None,
            "sources": [{"sub": False, "chr": chr_p, "hfur": hfur}],
            "materials": mats,
        })
    return {"module": module, "archive": archive, "models": models}


def build_gear_builds():
    weap_cat, arm_cat = load_avatar_catalogs()

    def load_csv(name: str):
        with (TABLES / f"{name}.csv").open(encoding="utf-8-sig") as f:
            return list(csv.DictReader(f))

    armors_csv = {int(r["总表ID"]): r for r in load_csv("equipdata_armor_防具") if r["总表ID"].isdigit()}
    packs = []

    # ---- 1. EST (em013, 31 arcs) ----
    with (ROOT / "estrellian-mod/G3_GEAR_20261213.csv").open(encoding="utf-8-sig") as f:
        g3_eq = {int(r["OL编号"]): r for r in csv.DictReader(f)}
    EST_LO = {0: 103111, 1: 133111, 2: 143111, 3: 173111, 6: 113111, 7: 123111, 8: 213122, 9: 183111, 10: 193111, 11: 153111, 12: 163111}
    for w in WEAPONS_LIST:
        entry = weap_cat[g3_eq[EST_LO[w]]["男模型"]]
        packs.append(make_gear_pack("mhol-estrellian", f"mhol\\est\\w{w:02}", f"arc/weapon/w{w:02}/001.arc", w, entry))
    for sex, field in (("m", "男模型"), ("f", "女模型")):
        for un, kind in enumerate("kg"):
            for slot, i in enumerate((0, 2, 1, 3, 4)):
                entry = arm_cat[g3_eq[65361 + 5 * un + i][field]]
                packs.append(make_gear_pack("mhol-estrellian", f"mhol\\est\\{sex}{kind}\\{PARTS[slot]}", f"arc/player/com/{sex}/001/body.arc", None, entry))

    # ---- 2. CAL (em013_u01, 31 arcs) ----
    for w in WEAPONS_LIST:
        label = WEAPON_LABELS[w]
        tbl_name = next(p.stem for p in TABLES.glob(f"equipdata*_{label}.csv") if "__" not in p.name)
        rows = [z for z in load_csv(tbl_name) if z["模型资源(男)"].endswith("0209") and z["稀有度"] in ("10", "14")]
        entry = weap_cat[rows[0]["模型资源(男)"]]
        packs.append(make_gear_pack("mhol-estrellian", f"mhol\\cal\\w{w:02}", f"arc/weapon/w{w:02}/001.arc", w, entry))
    for sex, field in (("m", "男"), ("f", "女")):
        for un, kind in enumerate("kg"):
            for slot, i in enumerate((0, 2, 1, 3, 4)):
                a = armors_csv[65521 + 5 * un + i]
                entry = arm_cat[a[f"模型资源({field})"]]
                packs.append(make_gear_pack("mhol-estrellian", f"mhol\\cal\\{sex}{kind}\\{PARTS[slot]}", f"arc/player/com/{sex}/001/body.arc", None, entry))

    # ---- 3. ARB (em013_u02, 31 arcs) ----
    # Match exact avatar IDs ending in 0545 (em013_u02!)
    for w in WEAPONS_LIST:
        label = WEAPON_LABELS[w]
        tbl_name = next(p.stem for p in TABLES.glob(f"equipdata*_{label}.csv") if "__" not in p.name)
        rows = [z for z in load_csv(tbl_name) if z["模型资源(男)"].endswith("0545")]
        assert rows, f"Missing arb weapon w{w:02}"
        entry = weap_cat[rows[0]["模型资源(男)"]]
        packs.append(make_gear_pack("mhol-estrellian", f"mhol\\arb\\w{w:02}", f"arc/weapon/w{w:02}/001.arc", w, entry))
    # Exact Arbiter avatar IDs: {part_digit}{sex_digit 1=m/2=f}{kind_digit 1=k/2=g}545
    # part_digit: 1=helm, 2=arm, 3=body, 4=wst, 5=leg
    ARB_PART_DIGIT = {"helm": 1, "body": 3, "arm": 2, "wst": 4, "leg": 5}
    for sex, sdigit in (("m", 1), ("f", 2)):
        for kind, kdigit in (("k", 1), ("g", 2)):
            for part in PARTS:
                aid = f"{ARB_PART_DIGIT[part]}{sdigit}{kdigit}545"
                entry = arm_cat[aid]
                packs.append(make_gear_pack("mhol-estrellian", f"mhol\\arb\\{sex}{kind}\\{part}", f"arc/player/com/{sex}/001/body.arc", None, entry))

    # ---- 4. NBY & NBYR (em049 / em049_u01, 62 arcs) ----
    for i, prefix in enumerate(("nby", "nbyr")):
        for w in WEAPONS_LIST:
            label = WEAPON_LABELS[w]
            tbl_name = next(p.stem for p in TABLES.glob(f"equipdata*_{label}.csv") if "__" not in p.name)
            rows = [
                r for r in load_csv(tbl_name)
                if r["图标ID"].lower().startswith("ep_nby_")
                and r["稀有度"] in (("10", "14") if i else ("9", "13"))
                and r["总表ID"].endswith("581" if i else ("226", "240", "303"))
            ]
            entry = weap_cat[rows[0]["模型资源(男)"]]
            packs.append(make_gear_pack("mhol-beetles", f"mhol\\{prefix}\\w{w:02}", f"arc/weapon/w{w:02}/001.arc", w, entry))
        for gun in (0, 1):
            for slot, olslot in enumerate((0, 2, 1, 3, 4)):
                a = armors_csv[[65291, 65561][i] + gun * 5 + olslot]
                for sex, field in (("m", "男"), ("f", "女")):
                    entry = arm_cat[a[f"模型资源({field})"]]
                    packs.append(make_gear_pack("mhol-beetles", f"mhol\\{prefix}\\{sex}{'g' if gun else 'k'}\\{PARTS[slot]}", f"arc/player/com/{sex}/001/body.arc", None, entry))

    # ---- 5. KDX (em010_u02, 30 arcs) ----
    KDX_AV = {0: "310516", 1: "340516", 2: "320516", 3: "330516", 6: "350516", 7: "370516", 9: "390516", 10: "400516", 11: "360516", 12: "380516"}
    for w in AOI_WEAPONS_LIST:
        entry = weap_cat[KDX_AV[w]]
        packs.append(make_gear_pack("mhol-aoi-hermitaur", f"mhol\\kdx\\w{w:02}", f"arc/weapon/w{w:02}/001.arc", w, entry))
    for gun in (0, 1):
        for slot, olslot in enumerate((0, 2, 1, 3, 4)):
            a = armors_csv[65671 + gun * 5 + olslot]
            for sex, field in (("m", "男"), ("f", "女")):
                entry = arm_cat[a[f"模型资源({field})"]]
                packs.append(make_gear_pack("mhol-aoi-hermitaur", f"mhol\\kdx\\{sex}{'g' if gun else 'k'}\\{PARTS[slot]}", f"arc/player/com/{sex}/001/body.arc", None, entry))

    assert len(packs) == 185, f"Expected 185 gear arcs, got {len(packs)}"
    # Verify exact set of 185 archives matches zz-ol-expansion/arc/mhol/{est,cal,arb,nby,nbyr,kdx}
    expected = {
        str(p.relative_to(EXP / "arc").with_suffix("")).replace("/", "\\")
        for sub in ("est", "cal", "arb", "nby", "nbyr", "kdx")
        for p in (EXP / "arc/mhol" / sub).rglob("*.arc")
    }
    actual = {p["archive"] for p in packs}
    assert actual == expected, f"Mismatch! missing={expected - actual}, extra={actual - expected}"

    raw_json = json.dumps(packs, separators=(",", ":")).encode("utf-8")
    assert b"D:\\" not in raw_json and b"d:\\" not in raw_json, "Absolute path leaked into gear_builds!"
    z = zlib.compress(raw_json, 9)
    (RECIPES / "gear_builds.json.z").write_bytes(z)
    print(f"[4/4] gear_builds.json.z: {len(packs)} gear archives (100% match with zz-ol-expansion), "
          f"raw={len(raw_json)}B -> zlib={len(z)}B")


if __name__ == "__main__":
    build_combat_tables()
    build_monster_builds()
    build_fx_builds()
    build_gear_builds()
    print("ALL 4 CLEAN-ROOM ZERO-ASSET RECIPES BUILT SUCCESSFULLY.")
