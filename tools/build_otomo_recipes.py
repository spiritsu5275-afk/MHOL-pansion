"""Generate zero-asset remapped Palico (Otomo) manifests (30xxx -> 60xxx craft items)
and recipes/otomo_spec.json (donor model IDs + HSV palettes for pure-Rust synthesis
directly from the user's local vanilla MHGU romfs/nativeNX/arc/otomo/mod/)."""
import json
import re
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parent.parent
GU = ROOT.parent
RECIPES = ROOT / "recipes"
OL_ZIP = GU / "release/ol怪拓展_v1.1.zip"
CJK_RE = re.compile(r"[\u4e00-\u9fff]")

OTOMO_MAP = [
    ("estrellian", "estrellian_otomo.json"),
    ("beetles", "em149_otomo.json"),
    ("aoi_hermitaur", "aoi_hermitaur_otomo.json"),
]

# Pure clean-room synthesis recipes (donor vanilla GU Palico model IDs + HSV grading params)
OTOMO_SPEC = {
    "schema": "mhol-pansion-otomo-spec-v1",
    "zero_asset_distribution": True,
    "sets": [
        {
            "module": "mhol-estrellian",
            "id": 20000,
            "model_id": 215,
            "donor_mid": 124,
            "primary_hue": 0.57,
            "accent_hue": 0.13,
            "sat_mul": 1.25,
            "val_mul": 1.08,
            "dark_tint": [35, 65, 115],
            "hi_tint": [235, 246, 255],
            "blend": 0.78,
            "hue_split": 0.55,
        },
        {
            "module": "mhol-estrellian",
            "id": 20001,
            "model_id": 216,
            "donor_mid": 124,
            "primary_hue": 0.77,
            "accent_hue": 0.53,
            "sat_mul": 1.15,
            "val_mul": 0.96,
            "dark_tint": [48, 28, 72],
            "hi_tint": [228, 222, 245],
            "blend": 0.80,
            "hue_split": 0.50,
        },
        {
            "module": "mhol-estrellian",
            "id": 20002,
            "model_id": 217,
            "donor_mid": 67,
            "primary_hue": 0.98,
            "accent_hue": 0.11,
            "sat_mul": 1.35,
            "val_mul": 0.90,
            "dark_tint": [36, 12, 16],
            "hi_tint": [255, 210, 130],
            "blend": 0.82,
            "hue_split": 0.45,
        },
        {
            "module": "mhol-beetles",
            "id": 20003,
            "model_id": 218,
            "donor_mid": 122,
            "primary_hue": 0.53,
            "accent_hue": 0.14,
            "sat_mul": 1.30,
            "val_mul": 1.05,
            "dark_tint": [18, 42, 64],
            "hi_tint": [190, 248, 255],
            "blend": 0.80,
            "hue_split": 0.42,
        },
        {
            "module": "mhol-beetles",
            "id": 20004,
            "model_id": 219,
            "donor_mid": 56,
            "primary_hue": 0.96,
            "accent_hue": 0.78,
            "sat_mul": 1.35,
            "val_mul": 0.94,
            "dark_tint": [52, 10, 22],
            "hi_tint": [255, 185, 200],
            "blend": 0.82,
            "hue_split": 0.45,
        },
        {
            "module": "mhol-aoi-hermitaur",
            "id": 20005,
            "model_id": 220,
            "donor_mid": 88,
            "primary_hue": 0.56,
            "accent_hue": 0.14,
            "sat_mul": 0.90,
            "val_mul": 0.72,
            "dark_tint": [18, 26, 36],
            "hi_tint": [225, 240, 248],
            "blend": 0.82,
            "hue_split": 0.38,
        },
    ],
}


def remap_craft(craft: dict, imap: dict[int, int]) -> int:
    changed = 0
    if "key_items" in craft:
        new_ki = []
        for x in craft["key_items"]:
            if x in imap:
                new_ki.append(imap[x])
                changed += 1
            else:
                new_ki.append(x)
        craft["key_items"] = new_ki
    for list_key in ("head_items", "body_items", "items"):
        if list_key in craft:
            new_rows = []
            for row in craft[list_key]:
                if isinstance(row, list) and len(row) >= 2 and row[0] in imap:
                    new_rows.append([imap[row[0]], *row[1:]])
                    changed += 1
                else:
                    new_rows.append(row)
            craft[list_key] = new_rows
    return changed


def main():
    remap = json.loads((RECIPES / "id_remap.json").read_text("utf-8"))
    imap = {int(k): v for k, v in remap["items"].items()}

    total_remaps = 0
    total_eng = 0
    with ZipFile(OL_ZIP) as zf:
        for sub, fname in OTOMO_MAP:
            src_name = f"zz-ol-expansion/romfs/nativeNX/table/equipment/otomo/{fname}"
            d = json.loads(zf.read(src_name).decode("utf-8-sig"))
            for section in ("armor", "weapons"):
                for entry in d.get(section, []):
                    if "craft" in entry:
                        total_remaps += remap_craft(entry["craft"], imap)
            out_txt = json.dumps(d, ensure_ascii=False, indent=2) + "\n"
            for m in re.finditer(r'"eng"\s*:\s*"([^"]*)"', out_txt):
                total_eng += 1
                assert not CJK_RE.search(m.group(1)), f"CJK in eng otomo {fname}: {m.group(1)}"
            dst = RECIPES / sub / "table/equipment/otomo" / fname
            dst.parent.mkdir(parents=True, exist_ok=True)
            dst.write_text(out_txt, encoding="utf-8")
            print(f"OK wrote {dst.relative_to(ROOT)} (armor={len(d['armor'])}, weapons={len(d['weapons'])})")

    (RECIPES / "otomo_spec.json").write_text(
        json.dumps(OTOMO_SPEC, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"OK wrote recipes/otomo_spec.json (6 Palico sets, {total_remaps} craft items remapped to 60xxx, eng={total_eng}/{total_eng} clean)")


if __name__ == "__main__":
    main()
