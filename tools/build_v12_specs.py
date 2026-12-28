"""Generate zero-asset v1.2 installation specifications:
1. recipes/quests_spec.json — Pure-metadata recipe for synthesizing all 9 Chapter 1 quests
   (q16000101..q16000302) directly from the user's local vanilla MHGU romfs templates
   with ZERO Capcom binary redistribution and ZERO legacy quest cache required.
2. recipes/monsters_spec.json — Pure-metadata CryEngine -> MHGU conversion recipe for
   all 9 Chapter 1 monster forms (em113_00..05, em149_00..01, em151_02) directly from
   the user's legitimate local MHOL 2.0 client.
"""
import json
import re
import struct
import zlib
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parent.parent
GU = ROOT.parent
RECIPES = ROOT / "recipes"
ROMFS_Q = GU / "data/romfs/nativeNX/loc/arc/quest"

EXT = 0x1BBFD18E
LINK = 0x00E0BB1C
MSG = 0x242BB29A
REM = 0x5B3C302D
BOSS = 0x2553701D
HAGI = 0x33A84E14

CJK_RE = re.compile(r"[\u4e00-\u9fff]")

# Map each remapped quest -> best matching vanilla GU quest ARC template in user's romfs
# Verified against d:/MHGU/data/romfs/nativeNX/loc/arc/quest/
TEMPLATE_QUEST_BY_MAP = {
    13: 11345,  # G3 Gore Magala (m13)
    5:  11331,  # G3/G4 Dunes/Desert template
    91: 11331,  # Dunes Night m91 (uses m01/m05 template, stage patched to 91)
    16: 11408,  # G4 Shagaru Sanctuary (m16)
    18: 11425,  # Sacred Pinnacle (m18)
    3:  11303,  # Deserted Island / Jungle / Marshlands fallback
}

# Verified vanilla templates that definitely exist in GU 1.4 romfs
VANILLA_CANDIDATES = [11408, 11345, 11425, 11338, 11113, 11303, 11331, 41016]

EN_QUEST_FALLBACK = {
    16000101: ("Advanced: Estrellian", "Hunters Guild", "Estrellian is a mystery. This fiery creature has a restless temper to match its flames.", "Slay an Estrellian"),
    16000102: ("Calamity Starfall", "Hunters Guild", "A crimson Calamity Estrellian has descended upon the dunes. Beware its dark flare.", "Slay a Calamity Estrellian"),
    16000103: ("Twilight Arbiter", "Hunters Guild", "Under the night sky of the Dunes, an Arbiter Estrellian commands blinding azure starfire.", "Slay an Arbiter Estrellian"),
    16000104: ("EX: Arbiter Estrellian", "Hunters Guild", "An apex Arbiter Estrellian awaits in the Sanctuary. Only elite hunters may challenge it.", "Slay an Arbiter Estrellian"),
    16000201: ("The Lightning Collector", "Hunters Guild", "Avoid the charged orbs.\r\nBreak the horn to weaken its cannon.", "Hunt a Lightenna"),
    16000202: ("Dragonflash Warrior", "Hunters Guild", "Watch for the red drones.\r\nBreak the horn to weaken its cannon.", "Hunt a Poikilos Lightenna"),
    16000203: ("EX: Twin Lightning", "Hunters Guild", "Two beetles circle the Sacred Pinnacle.\r\nRun outside the violet ring!", "Slay a Lightenna and\r\na Poikilos Lightenna"),
    16000301: ("Azure Crystal Pincer", "Hunters Guild", "A Gonngenn Hermitaur coated in volatile crystals has been sighted. Watch for shattering shards!", "Hunt a Gonngenn Hermitaur"),
    16000302: ("EX: Gonngenn Hermitaur", "Hunters Guild", "A fierce EX Gonngenn Hermitaur erupts with golden crystal blasts. Survive its onslaught!", "Slay a Gonngenn Hermitaur"),
}


def unpack_arc(raw: bytes):
    assert raw[:6] == b"ARC\0\x11\0"
    n = struct.unpack_from("<H", raw, 6)[0]
    out = []
    for i in range(n):
        row = 12 + 80 * i
        nm = raw[row : row + 64].split(b"\0", 1)[0].decode("ascii")
        k, cl, fl, st = struct.unpack_from("<4I", raw, row + 64)
        sz = fl & 0x1FFFFFFF
        p = raw[st : st + cl]
        d = zlib.decompress(p) if len(p) != sz or p.startswith(b"\x78") else p
        out.append((nm, k, d))
    return out


def parse_gmd(data: bytes):
    count, length, label_len = struct.unpack_from("<I4xII", data, 24)
    start = 41 + label_len
    fields = data[start:].decode("utf-8").split("\0")
    assert count == 7 and len(fields) == 8
    return fields[:7]


def pick_vanilla_template(map_id: int, is_ex: bool, is_dual: bool):
    if is_dual and (ROMFS_Q / "q0011425.arc").is_file():
        return 11425
    if map_id == 16 and (ROMFS_Q / "q0011408.arc").is_file():
        return 11408
    if map_id == 13 and (ROMFS_Q / "q0011345.arc").is_file():
        return 11345
    # Scan existing vanilla quests for matching map_id (or fall back to 11408)
    for cand in VANILLA_CANDIDATES:
        p = ROMFS_Q / f"q{cand:07d}.arc"
        if p.is_file():
            ents = unpack_arc(p.read_bytes())
            ext = next(d for _, k, d in ents if k == EXT)
            if ext[20] == map_id:
                return cand
    return 11408


def extract_rem_pools(rem_bytes: bytes, imap: dict[int, int]):
    """Parse GU REM reward table (0x5b3c302d) into structured clean-room pools."""
    flags = list(rem_bytes[8:12])
    entries = []
    off = 24
    while off + 4 <= len(rem_bytes):
        iid, qty, weight = struct.unpack_from("<HBB", rem_bytes, off)
        off += 4
        if iid == 0 and qty == 0 and weight == 0:
            continue
        if weight == 255:
            entries.append([0, 0, 255])
            continue
        entries.append([imap.get(iid, iid), qty, weight])
    # Trim trailing 0,0,0 padding after last 255 terminator
    while len(entries) > 1 and entries[-1] == [0, 0, 255] and entries[-2] == [0, 0, 255]:
        entries.pop()
    return {"flags": flags, "entries": entries}


def main():
    remap = json.loads((RECIPES / "id_remap.json").read_text("utf-8"))
    qmap = {int(k): v for k, v in remap["quests"].items()}
    imap = {int(k): v for k, v in remap["items"].items()}

    zips = [
        ("mhol-estrellian", GU / "release/星龙-P60-HD-适配1225SDK.zip", [10011398, 10011397, 10011399, 10011400]),
        ("mhol-beetles", GU / "release/电甲虫与绯甲虫-P34-HD-联机同步版.zip", [10014998, 10014999, 10014997]),
        ("mhol-aoi-hermitaur", GU / "release/葵盾蟹_GonngennHermitaur_1.1.zip", [10015103, 10015113]),
    ]

    quests_out = []
    for mod_id, zp, old_qids in zips:
        with ZipFile(zp) as zf:
            names = zf.namelist()
            for old_q in old_qids:
                new_q = qmap[old_q]
                hit = next(n for n in names if n.endswith(f"q{old_q}.arc"))
                ents = unpack_arc(zf.read(hit))
                ext = next(d for _, k, d in ents if k == EXT)
                qdl = next(d for _, k, d in ents if k == LINK)

                map_id = 91 if ext[20] == 61 else int(ext[20])
                quest_type = int(ext[16])
                star = int(ext[18])
                quest_rank = int(ext[19])
                time_limit = int(ext[22])
                entry_req = int(ext[26])
                fee = struct.unpack_from("<I", ext, 49)[0]
                zenny = struct.unpack_from("<I", ext, 57)[0]
                points = struct.unpack_from("<I", ext, 65)[0]
                hrp = struct.unpack_from("<I", ext, 77)[0]
                supply_triggers = list(ext[88:100])
                g_rank_tail = list(ext[165:168])
                m1 = struct.unpack_from("<H", ext, 32)[0]
                m2 = struct.unpack_from("<H", ext, 37)[0]
                is_dual = m2 != 0
                is_ex = new_q in (16000104, 16000203, 16000302)
                tpl_id = pick_vanilla_template(map_id, is_ex, is_dual)

                qdl_names = [s.rstrip(b"\0").decode("ascii") for _, s in struct.iter_unpack("<I16s", qdl[8:])]
                boss_spawns = []
                for nm, k, d in ents:
                    if k == BOSS:
                        leaf = nm.rsplit("\\", 1)[-1].replace("m61", "m91")
                        area = int(d[12])
                        yaw, x, y, z = struct.unpack_from("<4f", d, 16)
                        boss_spawns.append({
                            "name": leaf,
                            "area": area,
                            "yaw": round(yaw, 3),
                            "pos": [round(x, 3), round(y, 3), round(z, 3)],
                        })

                # Capture custom REM pools (rem_93xxxx or any REM containing remapped 60xxx items)
                rems = []
                for nm, k, d in ents:
                    if k == REM:
                        leaf = nm.rsplit("\\", 1)[-1]
                        parsed = extract_rem_pools(d, imap)
                        has_custom = leaf.startswith("rem_9") or any(e[0] >= 60000 for e in parsed["entries"])
                        if has_custom:
                            rems.append({"name": leaf, **parsed})

                # Capture all 7 language messages (guarantee 0 CJK in eng)
                messages = {}
                for nm, k, d in ents:
                    if k == MSG:
                        lang = nm.split("\\")[0]
                        fields = parse_gmd(d)
                        if lang == "eng":
                            fb = EN_QUEST_FALLBACK[new_q]
                            if any(CJK_RE.search(f) for f in fields[:5]):
                                fields[0], fields[1], fields[2], fields[4] = fb[0], fb[1], fb[2], fb[3]
                        messages[lang] = {
                            "title": fields[0],
                            "client": fields[1],
                            "description": fields[2],
                            "objective": fields[4],
                            "sub_objective": fields[6],
                        }

                # Ensure every eng field has 0 CJK
                for k_f, v_f in messages["eng"].items():
                    assert not CJK_RE.search(v_f), f"CJK in eng quest {new_q}.{k_f}: {v_f}"

                quests_out.append({
                    "module": mod_id,
                    "quest_id": new_q,
                    "template_quest_id": tpl_id,
                    "map_id": map_id,
                    "quest_type": quest_type,
                    "star": star,
                    "rank": quest_rank,
                    "time_limit": time_limit,
                    "entry_req": entry_req,
                    "fee": fee,
                    "zenny": zenny,
                    "points": points,
                    "hrp": hrp,
                    "supply_triggers": supply_triggers,
                    "g_rank_tail": g_rank_tail,
                    "objective_bytes": list(ext[29:46]),
                    "boss_rows": [list(ext[100:113]), list(ext[113:126])],
                    "qdl_boss_slots": [s.replace("m61", "m91") for s in qdl_names[:5]],
                    "qdl_rem_slots": qdl_names[8:13],
                    "spawns": boss_spawns,
                    "custom_rems": rems,
                    "messages": messages,
                })
                print(f"SPEC quest q{new_q} ({mod_id:18s}) tpl=q{tpl_id:07d} map={map_id:2d} star={star:2d} spawns={len(boss_spawns)} rems={len(rems)} title_en={messages['eng']['title']!r}")

    q_spec = {
        "schema": "mhol-pansion-quests-spec-v1",
        "zero_asset_distribution": True,
        "quests": quests_out,
    }
    (RECIPES / "quests_spec.json").write_text(json.dumps(q_spec, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    # 2. Build zero-asset monsters_spec.json (CryEngine source paths + GU enemy synthesis params)
    # Extract clean hagi carve weights directly from existing built ARCs (remapped to 60xxx)
    hagi_by_stem = {}
    for mod_id, zp, _ in zips:
        with ZipFile(zp) as zf:
            for name in zf.namelist():
                if "/arc/enemy/em" in name and name.endswith(".arc"):
                    stem = Path(name).stem
                    ents = unpack_arc(zf.read(name))
                    carves = []
                    for _, k, d in ents:
                        if k == HAGI:
                            for off in range(26, len(d) - 3, 4):
                                w, qty, iid = struct.unpack_from("<BBH", d, off)
                                if w != 255 and iid != 0:
                                    carves.append([imap.get(iid, iid), qty, w])
                            break
                    hagi_by_stem[stem] = carves

    monsters_spec = {
        "schema": "mhol-pansion-monsters-spec-v1",
        "zero_asset_distribution": True,
        "monsters": [
            {
                "module": "mhol-estrellian",
                "stem": "em113_00",
                "species_id": 113,
                "chr_path": "objects/characters/monster/em013/em013a.chr",
                "mtl_path": "objects/characters/monster/em013/em013.mtl",
                "caf_dir": "animations/monster/em013/",
                "icon_key": "GUI/mhol/species/em113_00.tex",
                "icon_ol_candidates": [
                    "libs/ui/flashassets/images/illustratebook/monstericon/60130_xinglong.png",
                    "libs/ui/flashassets/images/battlegroundicon/60130.png"
                ],
                "route_template_enemy": "em071_00",
                "scale": 1.15,
                "base_hp": 5000,
                "texture_style": "standard",
                "hagi_carves": hagi_by_stem.get("em113_00", []),
            },
            {
                "module": "mhol-estrellian",
                "stem": "em113_01",
                "species_id": 369,
                "chr_path": "objects/characters/monster/m028/m028.chr",
                "mtl_path": "objects/characters/monster/m028/m028.mtl",
                "caf_dir": "animations/monster/m028/",
                "icon_key": "GUI/mhol/species/em113_01.tex",
                "icon_ol_candidates": [],
                "route_template_enemy": "em071_00",
                "scale": 1.0,
                "base_hp": 100,
                "texture_style": "standard",
                "hagi_carves": hagi_by_stem.get("em113_01", []),
            },
            {
                "module": "mhol-estrellian",
                "stem": "em113_02",
                "species_id": 625,
                "chr_path": "objects/characters/monster/em013/em013a.chr",
                "mtl_path": "objects/characters/monster/em013_u01/em013_u01.mtl",
                "caf_dir": "animations/monster/em013/",
                "icon_key": "GUI/mhol/species/em113_02.tex",
                "icon_ol_candidates": ["libs/ui/flashassets/images/battlegroundicon/60131.png"],
                "route_template_enemy": "em071_00",
                "scale": 1.20,
                "base_hp": 6200,
                "texture_style": "standard",
                "hagi_carves": hagi_by_stem.get("em113_02", []),
            },
            {
                "module": "mhol-estrellian",
                "stem": "em113_03",
                "species_id": 881,
                "chr_path": "objects/characters/monster/m028/m028.chr",
                "mtl_path": "objects/characters/monster/m028/m028.mtl",
                "caf_dir": "animations/monster/m028/",
                "icon_key": "GUI/mhol/species/em113_03.tex",
                "icon_ol_candidates": [],
                "route_template_enemy": "em071_00",
                "scale": 1.0,
                "base_hp": 100,
                "texture_style": "standard",
                "hagi_carves": hagi_by_stem.get("em113_03", []),
            },
            {
                "module": "mhol-estrellian",
                "stem": "em113_04",
                "species_id": 1137,
                "chr_path": "objects/characters/monster/em013/em013a.chr",
                "mtl_path": "objects/characters/monster/em013_u02/em013_u02.mtl",
                "caf_dir": "animations/monster/em013/",
                "icon_key": "GUI/mhol/species/em113_04.tex",
                "icon_ol_candidates": ["libs/ui/flashassets/images/battlegroundicon/60132.png"],
                "route_template_enemy": "em071_00",
                "scale": 1.18,
                "base_hp": 5800,
                "texture_style": "standard",
                "hagi_carves": hagi_by_stem.get("em113_04", []),
            },
            {
                "module": "mhol-estrellian",
                "stem": "em113_05",
                "species_id": 1393,
                "chr_path": "objects/characters/monster/m028/m028.chr",
                "mtl_path": "objects/characters/monster/m028/m028.mtl",
                "caf_dir": "animations/monster/m028/",
                "icon_key": "GUI/mhol/species/em113_05.tex",
                "icon_ol_candidates": [],
                "route_template_enemy": "em071_00",
                "scale": 1.0,
                "base_hp": 100,
                "texture_style": "standard",
                "hagi_carves": hagi_by_stem.get("em113_05", []),
            },
            {
                "module": "mhol-beetles",
                "stem": "em149_00",
                "species_id": 149,
                "chr_path": "objects/characters/monster/em049/em049.chr",
                "mtl_path": "objects/characters/monster/em049/em049.mtl",
                "caf_dir": "animations/monster/em049/",
                "icon_key": "GUI/mhol/species/em149_00.tex",
                "icon_ol_candidates": ["libs/ui/flashassets/images/battlegroundicon/60490.png"],
                "route_template_enemy": "em076_00",
                "scale": 1.25,
                "base_hp": 4850,
                "texture_style": "standard",
                "hagi_carves": hagi_by_stem.get("em149_00", []),
            },
            {
                "module": "mhol-beetles",
                "stem": "em149_01",
                "species_id": 405,
                "chr_path": "objects/characters/monster/em049/em049.chr",
                "mtl_path": "objects/characters/monster/em049_u01/em049_u01_d1.mtl",
                "caf_dir": "animations/monster/em049/",
                "icon_key": "GUI/mhol/species/em149_01.tex",
                "icon_ol_candidates": ["libs/ui/flashassets/images/battlegroundicon/60491.png"],
                "route_template_enemy": "em007_00",
                "scale": 1.25,
                "base_hp": 5850,
                "texture_style": "standard",
                "hagi_carves": hagi_by_stem.get("em149_01", []),
            },
            {
                "module": "mhol-aoi-hermitaur",
                "stem": "em151_02",
                "species_id": 663,
                "chr_path": "objects/characters/monster/em010_u02/em010_u02.chr",
                "mtl_path": "objects/characters/monster/em010_u02/em010_u02.mtl",
                "caf_dir": "animations/monster/em010/",
                "icon_key": "GUI/mhol/species/em151_02.tex",
                "icon_ol_candidates": ["libs/ui/flashassets/images/battlegroundicon/60102.png"],
                "route_template_enemy": "em019_00",
                "scale": 1.0,
                "base_hp": 6400,
                "texture_style": "gold_crystal",
                "hagi_carves": hagi_by_stem.get("em151_02", []),
            },
        ],
    }
    (RECIPES / "monsters_spec.json").write_text(
        json.dumps(monsters_spec, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"OK wrote recipes/quests_spec.json ({len(quests_out)} quests) & recipes/monsters_spec.json ({len(monsters_spec['monsters'])} monsters)")


if __name__ == "__main__":
    main()
