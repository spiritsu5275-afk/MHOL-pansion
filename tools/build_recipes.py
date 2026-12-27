"""Build zero-asset MHOL-pansion 1.0 recipes:
1. Deterministically remap all Estrellian / Lightenna / Gonngenn Hermitaur IDs
   into the conflict-free MHOL-pansion global ID charter (registry/ids.toml).
2. Populate 100% English localization (reusing estrellian export-en-de + complete
   MH-style translations for Calamity Estrellian, Lightenna, Poikilos Lightenna,
   and Gonngenn Hermitaur), asserting zero remaining Chinese characters in 'eng'.
3. Emit pure-metadata JSON tables, id_remap.json, and manifest.json under
   d:/MHGU/mhol-pansion/recipes/ (ZERO copyrighted game assets included).
"""
import hashlib
import json
import re
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parent.parent
GU = ROOT.parent
RECIPES = ROOT / "recipes"
EN_REF = GU / "estrellian-mod/export-en-de/stage/mods/estrellian/romfs/nativeNX/table"

ZIPS = {
    "estrellian": GU / "release/星龙-P60-HD-适配1225SDK.zip",
    "beetles": GU / "release/电甲虫与绯甲虫-P33-HD-适配1225SDK.zip",
    "aoi_hermitaur": GU / "release/葵盾蟹_GonngennHermitaur_1.1.zip",
}

CJK_RE = re.compile(r"[\u4e00-\u9fff]")

# ---------------------------------------------------------------------------
# Deterministic Global ID Remap Tables (aligned with registry/ids.toml)
# ---------------------------------------------------------------------------
QUEST_MAP = {
    10011398: 16000101,  # Estrellian G★3
    10011397: 16000102,  # Calamity Estrellian G★4
    10011399: 16000103,  # Arbiter Estrellian G★4
    10011400: 16000104,  # [EX] Arbiter Estrellian
    10014998: 16000201,  # Lightenna G★3
    10014999: 16000202,  # Poikilos Lightenna G★4
    10014997: 16000203,  # [EX] Twin Storm
    10015103: 16000301,  # Gonngenn Hermitaur G★3
    10015113: 16000302,  # [EX] Gonngenn Hermitaur
}

ITEM_MAP = {}
for i in range(38):  # Estrellian 30113..30150 -> 60100..60137
    ITEM_MAP[30113 + i] = 60100 + i
for i in range(10):  # Lightenna 30151..30160 -> 60200..60209
    ITEM_MAP[30151 + i] = 60200 + i
for i in range(11):  # Poikilos Lightenna 30405..30415 -> 60210..60220
    ITEM_MAP[30405 + i] = 60210 + i
for i in range(11):  # Gonngenn Hermitaur 30663..30673 -> 60300..60310
    ITEM_MAP[30663 + i] = 60300 + i

ARMOR_MAP = {}
MODEL_MAP = {}
for i in range(12):  # Estrellian 1313..1324 / 913..924 -> 60010..60021
    ARMOR_MAP[1313 + i] = 60010 + i
    MODEL_MAP[913 + i] = 60010 + i
for i in range(8):   # Beetles 1360..1367 / 960..967 -> 60030..60037
    ARMOR_MAP[1360 + i] = 60030 + i
    MODEL_MAP[960 + i] = 60030 + i
for i in range(4):   # Aoi Hermitaur 1372..1375 / 972..975 -> 60050..60053
    ARMOR_MAP[1372 + i] = 60050 + i
    MODEL_MAP[972 + i] = 60050 + i

# Weapons: deterministic sorted allocation per module
EST_WPN_OLD = [
    21000, 21001, 21002, 21003, 21006, 21007, 21008, 21009, 21010, 21011, 21012,
    21020, 21021, 21022, 21023, 21026, 21027, 21028, 21029, 21030, 21031, 21032,
    21040, 21041, 21042, 21043, 21046, 21047, 21048, 21049, 21050, 21051, 21052,
]
WEAPON_MAP = {old: 55100 + idx for idx, old in enumerate(EST_WPN_OLD)}
for i in range(11):
    WEAPON_MAP[20149 + i] = 55200 + i
    WEAPON_MAP[20405 + i] = 55211 + i
for i in range(10):
    WEAPON_MAP[20663 + i] = 55300 + i

# ---------------------------------------------------------------------------
# Complete English Localization Dictionaries
# ---------------------------------------------------------------------------
EN_ITEMS = {
    # Calamity Estrellian (30139..30150)
    30139: ("Calamity Nectar", "Eerie crimson nectar distilled by a Calamity Estrellian. Pulses with sinister heat."),
    30140: ("Calamity Fellwing", "Tough wing membrane from a Calamity Estrellian, scorched with dark starlight."),
    30141: ("Calamity Hardhorn", "Twisted G-rank horn of a Calamity Estrellian. Channels violent bursts of flare."),
    30142: ("Calamity Cortex", "Thick obsidian-crimson shell of a Calamity Estrellian. Nearly impervious to blades."),
    30143: ("Calamity Thickscale", "Heavy scale shed by a Calamity Estrellian, glowing like dying embers."),
    30144: ("Calamity Razorwing", "Razor-sharp wing from a Calamity Butterfly. Burns to the touch."),
    30145: ("Calamity Lash", "Whip-like tail of a Calamity Estrellian, ridged with scorching spines."),
    30146: ("Calamity Dragonblood", "Volatile elder-grade blood from a Calamity Estrellian."),
    30147: ("Calamity Hardclaw", "Jagged crimson claw of a Calamity Estrellian, capable of rending steel."),
    30148: ("Calamity Shiftblood", "Mutating crimson blood that reacts violently to starlight energy."),
    30149: ("Calamity Husk", "Hardened outer carapace left behind when a Calamity Estrellian unleashes its form."),
    30150: ("Calamity Mantle", "A mythic jewel formed within a Calamity Estrellian. Radiant with ominous power."),
    # Lightenna (30151..30160)
    30151: ("Lightenna Cortex", "Thick conductive carapace of a Lightenna. Stores immense electrostatic charge."),
    30152: ("Lightenna Razorwing", "Serrated chitin wing from a Lightenna. Slices through air with a crackling hum."),
    30153: ("Voltaic Nectar", "Highly charged fluid secreted by a Lightenna. Sparks violently on impact."),
    30154: ("Lightenna Heavy Jaw", "Crushing mandible of a Lightenna, capable of clamping prey in a lightning vise."),
    30155: ("Lightenna Lash", "Bristled tail-whip of a Lightenna used to discharge arcing bolts."),
    30156: ("Lightenna Hardhorn", "Dense forked horn of a Lightenna. Acts as a natural lightning rod."),
    30157: ("Lightenna Thunderhorn", "Overcharged apical horn of a Lightenna. Emits a blinding blue arc."),
    30158: ("Lightenna Chitin", "Refined biopolymer extracted from Lightenna shells. Prized for high-voltage gear."),
    30159: ("Lightenna Bladecarapace", "Razor-edged dorsal plate from a Lightenna."),
    30160: ("Lightenna Voltneedle", "Needle-like barb from a Lightenna that conducts positive electrical charges."),
    # Poikilos Lightenna (30405..30415)
    30405: ("Poikilos Cortex", "Scarlet armored carapace of a Poikilos Lightenna, imbued with dragon energy."),
    30406: ("Poikilos Razorwing", "Crimson wing blade of a Poikilos Lightenna that leaves trailing dragon sparks."),
    30407: ("Dragonbane Nectar", "Corrosive dragon-charged nectar harvested from a Poikilos Lightenna."),
    30408: ("Poikilos Heavy Jaw", "Scarlet mandible of a Poikilos Lightenna, tempered by dragonfire."),
    30409: ("Poikilos Lash", "Barbed scarlet tail of a Poikilos Lightenna."),
    30410: ("Poikilos Hardhorn", "Crimson horn of a Poikilos Lightenna that channels volatile dragon bolts."),
    30411: ("Poikilos Dragonhorn", "Rare dragon-infused horn of a Poikilos Lightenna. Crackles with crimson lightning."),
    30412: ("Poikilos Chitin", "Scarlet chitin from a Poikilos Lightenna, resistant to elemental overload."),
    30413: ("Poikilos Bladecarapace", "Sharp crimson armor plate from a Poikilos Lightenna."),
    30414: ("Poikilos Dragonneedle", "Crimson barb from a Poikilos Lightenna that discharges dragon energy."),
    30415: ("Crimson & Azure Ticket", "Proof of surviving the Twin Storm EX hunt. Used to forge ultimate Lightenna R gear."),
    # Gonngenn Hermitaur (30663..30673)
    30663: ("Gonngenn Blue Claw", "Azure pincer of a Gonngenn Hermitaur, hardened by crystal deposits."),
    30664: ("Gonngenn Black Shell", "Jet-black carapace from a Gonngenn Hermitaur."),
    30665: ("Gonngenn Ebony Leg", "Sturdy dark leg of a Gonngenn Hermitaur built for subterranean charges."),
    30666: ("Gonngenn Carapace", "Reinforced chest carapace of a Gonngenn Hermitaur."),
    30667: ("Gonngenn Cortex", "G-rank armored shell of a Gonngenn Hermitaur, glinting with golden veins."),
    30668: ("Gonngenn Heavy Jaw", "Dense pincer-jaw of a Gonngenn Hermitaur."),
    30669: ("Sturdy Silver Horn", "Silver-hued trophy horn from a Gonngenn Hermitaur's borrowed skull."),
    30670: ("Gonngenn Crystal Claw", "Crystalline pincer of a Gonngenn Hermitaur that bursts with volatile shards."),
    30671: ("Gonngenn Crystal", "Luminous golden-blue crystal grown on a Gonngenn Hermitaur's shell."),
    30672: ("Fine Black Pearl", "Lustrous obsidian pearl formed deep inside a Gonngenn Hermitaur."),
    30673: ("Gonngenn Crystal Ticket", "Proof of conquering the EX Gonngenn Hermitaur. Unlocks ultimate Iwato/Yokage S gear."),
}

EN_WEAPONS = {
    # Estrellian (21000..21012)
    21000: ("Planetary Cleaver", "A greatsword forged from Estrellian plates. Radiates steady starlight."),
    21001: ("Meteor Fall", "A sword and shield crafted from Estrellian carapace, light as a falling star."),
    21002: ("Vanguard Starhammer", "A heavy hammer forged from Estrellian cortex that crushes foes like a comet."),
    21003: ("Radiant Halberd", "An Estrellian lance shaped like a blazing solar spear."),
    21006: ("Fierce Phoenix Dawn", "An Estrellian light bowgun tuned for rapid starlight volleys."),
    21007: ("Sovereign Scaleblade", "A long sword forged from gleaming Estrellian scales."),
    21008: ("Star Keyblade Ichi", "A switch axe forged from Estrellian wings, shifting smoothly between forms."),
    21009: ("Luminous Bastion", "An Estrellian gunlance capable of firing concentrated starlight shells."),
    21010: ("Gilded Flame Bow", "A graceful bow strung with Estrellian sinew and golden feathers."),
    21011: ("Starshine Blades", "Twin Estrellian blades that carve dazzling arcs through the night."),
    21012: ("Celestial Feather Horn", "An Estrellian hunting horn whose chimes resonate like distant constellations."),
    # Arbiter Estrellian (21020..21032)
    21020: ("Planetary Ruin", "An Arbiter Estrellian greatsword brimming with destructive starfire."),
    21021: ("Starshatter Edge", "An Arbiter Estrellian sword and shield forged for relentless judgment."),
    21022: ("Laplace Casket", "An Arbiter Estrellian hammer sealed with swirling blue starfire."),
    21023: ("Azure Wheel Halberd", "An Arbiter Estrellian lance that pierces defenses with astral force."),
    21026: ("Imperial Phoenix", "An Arbiter Estrellian light bowgun built for precision high-impact fire."),
    21027: ("Sovereign Drysea", "An Arbiter Estrellian long sword whose edge shimmers with pale blue flame."),
    21028: ("Astral Lockblade Void", "An Arbiter Estrellian switch axe harnessing collapsing starlight."),
    21029: ("Eightfold Star Array", "An Arbiter Estrellian gunlance with reinforced shelling output."),
    21030: ("Radiant Orbit Reversal", "An Arbiter Estrellian bow that bends arrows along lethal starlit arcs."),
    21031: ("Starlight Twins: Faint", "Arbiter Estrellian dual blades forged from azure starfire wings."),
    21032: ("Pureweave Starhorn", "An Arbiter Estrellian hunting horn echoing with serene astral harmony."),
    # Calamity Estrellian (21040..21052)
    21040: ("Planetary Ember", "A Calamity Estrellian greatsword smoldering with ominous crimson fire."),
    21041: ("Starbreaker", "A Calamity Estrellian sword and shield bathed in scorching calamity flames."),
    21042: ("Eclipse Starhammer", "A Calamity Estrellian hammer shaped like a darkened celestial orb."),
    21043: ("Ominous Halberd", "A Calamity Estrellian lance pulsing with dark ember trails."),
    21046: ("Silent Dusk", "A Calamity Estrellian light bowgun built for devastating elemental barrages."),
    21047: ("Sovereign Eclipse", "A Calamity Estrellian long sword shrouded in crimson flame."),
    21048: ("Star Keyblade Tri", "A Calamity Estrellian switch axe roaring with volatile starfire."),
    21049: ("Solar Bastion Kai", "A Calamity Estrellian gunlance reinforced for heavy wyvernfire blasts."),
    21050: ("Violet Soulflame Bow", "A Calamity Estrellian bow whose arrows sear targets with cursed fire."),
    21051: ("Starlight Twins: Eternal", "Calamity Estrellian dual blades forged from scorching crimson claws."),
    21052: ("Godslayer Starhorn", "A Calamity Estrellian hunting horn sounding the knell of falling stars."),
    # Lightenna (20149..20159)
    20149: ("St. Elmo Greatsword", "A Lightenna greatsword humming with positive electrostatic current."),
    20150: ("Daylight Insulator", "A Lightenna sword and shield plated in conductive azure chitin."),
    20151: ("Bipolar Thunderhammer", "A Lightenna hammer that unleashes twin-pole shockwaves on impact."),
    20152: ("Horizon Squall Lance", "A Lightenna lance that pierces like a bolt from a clear sky."),
    20153: ("Brilliance Boltgun", "A Lightenna light bowgun engineered for rapid thunder volleys."),
    20154: ("Raikiri Katana", "A Lightenna long sword capable of cleaving lightning itself."),
    20155: ("Thunder Catcher", "A Lightenna switch axe that converts stored current into explosive phials."),
    20156: ("Gauss Volt Gunlance", "A Lightenna gunlance accelerating shells through electromagnetic coils."),
    20157: ("Comet Plume Bow", "A Lightenna bow whose charged shots crackle with azure arcs."),
    20158: ("Arc Antenna Blades", "Twin Lightenna blades linked by surging blue lightning."),
    20159: ("Chime Bell Pop", "A Lightenna hunting horn whose electric resonance rallies nearby allies."),
    # Poikilos Lightenna (20405..20415)
    20405: ("Chrono Reversal Blade", "A Poikilos Lightenna greatsword brimming with crimson dragon lightning."),
    20406: ("Rose Knight's Oath", "A Poikilos Lightenna sword and shield adorned with scarlet barbs."),
    20407: ("Otherworld Crown", "A Poikilos Lightenna hammer that shatters foes with dragon-charged blows."),
    20408: ("Deicide Crimson Lance", "A Poikilos Lightenna lance stained scarlet with dragon energy."),
    20409: ("Underworld Gate", "A Poikilos Lightenna light bowgun firing rapid crimson dragon rounds."),
    20410: ("Arbiter's Trial Blade", "A Poikilos Lightenna long sword humming with volatile crimson static."),
    20411: ("Arc Axe: Child of Light", "A Poikilos Lightenna switch axe discharging dragon-lightning phials."),
    20412: ("Five-Star Silver Cannon", "A Poikilos Lightenna gunlance engineered for devastating burst shells."),
    20413: ("Dusk Raven Bow", "A Poikilos Lightenna bow strung with conductive scarlet filaments."),
    20414: ("Scarlet Twins: Gladias", "Twin Poikilos Lightenna blades forged from razor-sharp crimson horns."),
    20415: ("Shadow Melody Pipes", "A Poikilos Lightenna hunting horn playing haunting battle dirges."),
    # Gonngenn Hermitaur (20663..20672)
    20663: ("Realm of Contempt", "A Gonngenn Hermitaur greatsword inlaid with razor-hard azure crystal."),
    20664: ("Trefoil Magistrate", "A Gonngenn Hermitaur sword and shield combining stout defense with water power."),
    20665: ("Springwell Hammer", "A heavy Gonngenn Hermitaur hammer crowned with a massive crystal shell."),
    20666: ("Meikiri Spear", "A Gonngenn Hermitaur lance forged from ebony shell and silver horn."),
    20667: ("Aoi Star Musket", "A Gonngenn Hermitaur light bowgun excelling at rapid Pierce and Water shots."),
    20668: ("Echizen Yasutsugu", "A Gonngenn Hermitaur long sword tempered to a gleaming crystalline edge."),
    20669: ("Captain's Barrel", "A Gonngenn Hermitaur gunlance reinforced with dense crystal armor."),
    20670: ("Tokaido's Finest", "A Gonngenn Hermitaur bow famed for its swift, piercing water arrows."),
    20671: ("Twin Blades of Wrath", "Dual blades carved from a Gonngenn Hermitaur's crystalline pincers."),
    20672: ("Mikawa Resonance", "A Gonngenn Hermitaur hunting horn whose deep tones carry across the battlefield."),
}

PART_BLADE = ["Helm", "Mail", "Vambraces", "Faulds", "Greaves"]
PART_GUNNER = ["Cap", "Vest", "Guards", "Coat", "Leggings"]

ARMOR_SERIES_EN = {
    1313: ("Estrellian", True, "S", "Blademaster armor forged from Estrellian materials. Upgrade to R with an Estrellian Mantle."),
    1314: ("Estrellian", False, "S", "Gunner armor forged from Estrellian materials. Upgrade to R with an Estrellian Mantle."),
    1315: ("Estrellian", True, "R", "Refined Estrellian R Blademaster armor radiating steady starlight."),
    1316: ("Estrellian", False, "R", "Refined Estrellian R Gunner armor radiating steady starlight."),
    1317: ("Zhewei", True, "S", "Arbiter Estrellian Blademaster armor. Upgrade to Lv2 (R) with an EX Arbiter Ticket to unlock set skills."),
    1318: ("Diting", False, "S", "Arbiter Estrellian Gunner armor. Upgrade to Lv2 (R) with an EX Arbiter Ticket to unlock set skills."),
    1319: ("Zhewei", True, "R", "Ultimate Arbiter Estrellian R Blademaster armor. Activates Arbiter's Power (3pc) and Arbiter's Soul (5pc)."),
    1320: ("Diting", False, "R", "Ultimate Arbiter Estrellian R Gunner armor. Activates Arbiter's Power (3pc) and Arbiter's Soul (5pc)."),
    1321: ("Calamity", True, "S", "Blademaster armor forged from Calamity Estrellian materials, pulsing with crimson ember."),
    1322: ("Calamity", False, "S", "Gunner armor forged from Calamity Estrellian materials, pulsing with crimson ember."),
    1323: ("Calamity", True, "R", "Refined Calamity Estrellian R Blademaster armor tempered in starfire."),
    1324: ("Calamity", False, "R", "Refined Calamity Estrellian R Gunner armor tempered in starfire."),
    1360: ("Silverflash", True, "S", "Lightenna Blademaster armor woven with conductive azure plates. Upgrade to R with a Crimson & Azure Ticket."),
    1361: ("Silverflash", False, "S", "Lightenna Gunner armor woven with conductive azure plates. Upgrade to R with a Crimson & Azure Ticket."),
    1362: ("Silverflash", True, "R", "Ultimate Lightenna R Blademaster armor that channels electrostatic surges."),
    1363: ("Silverflash", False, "R", "Ultimate Lightenna R Gunner armor that channels electrostatic surges."),
    1364: ("Crimsonflash", True, "S", "Poikilos Lightenna Blademaster armor infused with scarlet dragon lightning."),
    1365: ("Crimsonflash", False, "S", "Poikilos Lightenna Gunner armor infused with scarlet dragon lightning."),
    1366: ("Crimsonflash", True, "R", "Ultimate Poikilos Lightenna R Blademaster armor crackling with crimson arcs."),
    1367: ("Crimsonflash", False, "R", "Ultimate Poikilos Lightenna R Gunner armor crackling with crimson arcs."),
    1372: ("Iwato", True, "", "Gonngenn Hermitaur Blademaster armor. 3pc: Crystal Scatter; 5pc: Crystal Burst."),
    1373: ("Yokage", False, "", "Gonngenn Hermitaur Gunner armor. 3pc: Crystal Scatter; 5pc: Crystal Burst."),
    1374: ("Iwato", True, "S", "EX Gonngenn Hermitaur Blademaster armor with enhanced defense and slots. Mixes freely with base Iwato."),
    1375: ("Yokage", False, "S", "EX Gonngenn Hermitaur Gunner armor with enhanced defense and slots. Mixes freely with base Yokage."),
}


def load_estrellian_en_ref():
    """Load hand-polished English names/details from estrellian export-en-de if available."""
    ref_items, ref_wpns = {}, {}
    if not EN_REF.is_dir():
        return ref_items, ref_wpns
    for p in EN_REF.rglob("*.json"):
        try:
            d = json.loads(p.read_text("utf-8-sig"))
        except Exception:
            continue
        if "items" in d:
            for it in d["items"]:
                en = it.get("name", {}).get("eng", "")
                if en and not CJK_RE.search(en):
                    ref_items[it["id"]] = (en, it.get("details", {}).get("eng", ""))
    return ref_items, ref_wpns


def remap_recipe_obj(obj):
    """Recursively remap item/weapon/armor/quest IDs inside a JSON recipe/table object."""
    if isinstance(obj, list):
        return [remap_recipe_obj(x) for x in obj]
    if not isinstance(obj, dict):
        return obj
    out = {}
    for k, v in obj.items():
        if k == "item" and isinstance(v, int) and v in ITEM_MAP:
            out[k] = ITEM_MAP[v]
        elif k in ("item_id", "ticket") and isinstance(v, int) and v in ITEM_MAP:
            out[k] = ITEM_MAP[v]
        elif k == "materials" and isinstance(v, list):
            new_m = []
            for m in v:
                if isinstance(m, list) and len(m) >= 2 and m[0] in ITEM_MAP:
                    new_m.append([ITEM_MAP[m[0]], *m[1:]])
                elif isinstance(m, dict):
                    new_m.append(remap_recipe_obj(m))
                else:
                    new_m.append(m)
            out[k] = new_m
        elif k in ("quest_id",) and isinstance(v, int) and v in QUEST_MAP:
            out[k] = QUEST_MAP[v]
        elif k == "required_map" and v == 61:
            out[k] = 80
        else:
            out[k] = remap_recipe_obj(v)
    return out


def process_module(mod_key, zip_path, ref_items):
    mod_out = RECIPES / mod_key / "table"
    mod_out.mkdir(parents=True, exist_ok=True)
    eng_total = 0
    eng_cjk = 0
    files_written = []

    with ZipFile(zip_path) as zf:
        for name in sorted(zf.namelist()):
            if "/table/" not in name or not name.endswith(".json"):
                continue
            rel_table = name.split("/table/", 1)[1]
            data = json.loads(zf.read(name).decode("utf-8-sig"))

            # 1. Quest table
            if rel_table.startswith("quest/"):
                qs = data.get("quests", [])
                for q in qs:
                    old_q = q.get("quest_id", q.get("id"))
                    if old_q in QUEST_MAP:
                        new_q = QUEST_MAP[old_q]
                        if "quest_id" in q:
                            q["quest_id"] = new_q
                        if "id" in q:
                            q["id"] = new_q
                    # Only Arbiter Estrellian (16000103, formerly 10011399) uses Dunes Night m91
                    if mod_key == "estrellian" and q.get("quest_id") == 16000103:
                        q["required_map"] = 91
                    # Ensure SDK u32 icons are set cleanly
                    if mod_key == "estrellian":
                        ic_map = {16000101: [60130], 16000102: [60134], 16000103: [60132], 16000104: [60132]}
                        q["icons"] = ic_map.get(q.get("quest_id"), [60130])
                    elif mod_key == "beetles":
                        ic_map = {16000201: [60490], 16000202: [60491], 16000203: [60490, 60491]}
                        q["icons"] = ic_map.get(q.get("quest_id"), [60490])
                    elif mod_key == "aoi_hermitaur":
                        q["icons"] = [60512]

            # 2. Quest-category files (rename filename to new quest_id)
            elif rel_table.startswith("quest-category/"):
                m = re.match(r"quest-category/(\d+)\.json$", rel_table)
                if m and int(m.group(1)) in QUEST_MAP:
                    new_qid = QUEST_MAP[int(m.group(1))]
                    rel_table = f"quest-category/{new_qid}.json"
                    if "quest_id" in data:
                        data["quest_id"] = new_qid

            # 3. Item table
            elif rel_table.startswith("item/"):
                for it in data.get("items", []):
                    old_id = it["id"]
                    new_id = ITEM_MAP[old_id]
                    it["id"] = new_id
                    if "sort_id" in it:
                        it["sort_id"] = new_id
                    en_n, en_d = EN_ITEMS.get(old_id, ref_items.get(old_id, (None, None)))
                    if en_n:
                        it["name"]["eng"] = en_n
                    for dk in ("details", "description", "explain"):
                        if dk in it and isinstance(it[dk], dict):
                            if en_d:
                                it[dk]["eng"] = en_d
                            elif CJK_RE.search(it[dk].get("eng", "")):
                                it[dk]["eng"] = f"Rare material harvested from an MHOL monster ({it['name'].get('eng', 'MHOL')})."

            # 4. Armor table
            elif rel_table.startswith("equipment/armor/"):
                for eq in data.get("equipments", []):
                    old_id = eq["id"]
                    old_model = eq.get("model_id")
                    new_id = ARMOR_MAP[old_id]
                    eq["id"] = new_id
                    if "sort_id" in eq:
                        eq["sort_id"] = new_id
                    if old_model in MODEL_MAP:
                        eq["model_id"] = MODEL_MAP[old_model]
                    prefix, is_blade, suffix, desc = ARMOR_SERIES_EN[old_id]
                    part_word = (PART_BLADE if is_blade else PART_GUNNER)[eq["part"]]
                    en_name = f"{prefix} {part_word}" + (f" {suffix}" if suffix else "")
                    eq["name"]["eng"] = en_name
                    for dk in ("details", "description", "explain"):
                        if dk in eq and isinstance(eq[dk], dict):
                            eq[dk]["eng"] = desc
                    for rk in ("forge_recipe", "upgrade_recipe", "levels"):
                        if rk in eq:
                            eq[rk] = remap_recipe_obj(eq[rk])

            # 5. Weapon table
            elif rel_table.startswith("equipment/weapon/"):
                for eq in data.get("equipments", []):
                    old_id = eq["id"]
                    new_id = WEAPON_MAP[old_id]
                    eq["id"] = new_id
                    if "sort_id" in eq:
                        eq["sort_id"] = new_id
                    en_n, en_d = EN_WEAPONS[old_id]
                    eq["name"]["eng"] = en_n
                    for nk in ("final_name", "limit_name", "max_name"):
                        if nk in eq and isinstance(eq[nk], dict):
                            eq[nk]["eng"] = f"{en_n} EX"
                    for dk in ("details", "description", "explain"):
                        if dk in eq and isinstance(eq[dk], dict):
                            eq[dk]["eng"] = en_d
                    for dk in ("final_details", "limit_details"):
                        if dk in eq and isinstance(eq[dk], dict):
                            eq[dk]["eng"] = f"{en_d} Fully awakened ultimate form."
                    if isinstance(eq.get("levels"), list):
                        for li, lv in enumerate(eq["levels"]):
                            if not isinstance(lv, dict):
                                continue
                            lv_name = en_n if li == 0 else f"{en_n} EX"
                            lv_desc = en_d if li == 0 else f"{en_d} Fully awakened ultimate form."
                            for nk in ("name", "final_name"):
                                if nk in lv and isinstance(lv[nk], dict):
                                    lv[nk]["eng"] = lv_name
                            for dk in ("details", "description", "explain"):
                                if dk in lv and isinstance(lv[dk], dict):
                                    lv[dk]["eng"] = lv_desc
                    for rk in ("forge_recipe", "upgrade_recipe", "levels", "derivations", "derived_from"):
                        if rk in eq:
                            eq[rk] = remap_recipe_obj(eq[rk])

            # 6. Monster rewards table
            elif rel_table.startswith("monster_reward/"):
                data = remap_recipe_obj(data)

            # Verify zero CJK in eng fields
            out_txt = json.dumps(data, ensure_ascii=False, indent=2)
            for m in re.finditer(r'"eng"\s*:\s*"([^"]*)"', out_txt):
                eng_total += 1
                if CJK_RE.search(m.group(1)):
                    eng_cjk += 1
                    print(f"  WARN CJK in {mod_key}/{rel_table}: {m.group(1)}")

            dst = mod_out / rel_table
            dst.parent.mkdir(parents=True, exist_ok=True)
            dst.write_text(out_txt + "\n", encoding="utf-8")
            files_written.append(rel_table)

    assert eng_cjk == 0, f"{mod_key} still has {eng_cjk} Chinese strings in eng!"
    print(f"OK {mod_key:15s}: wrote {len(files_written):2d} recipe tables | eng={eng_total}/{eng_total} clean (0 CJK)")
    return files_written


def main():
    RECIPES.mkdir(parents=True, exist_ok=True)
    ref_items, _ = load_estrellian_en_ref()

    for mod_key, zp in ZIPS.items():
        process_module(mod_key, zp, ref_items)

    remap = {
        "schema": "mhol-pansion-id-remap-v1",
        "map": {"61": 91},
        "quests": {str(k): v for k, v in sorted(QUEST_MAP.items())},
        "items": {str(k): v for k, v in sorted(ITEM_MAP.items())},
        "armors": {str(k): v for k, v in sorted(ARMOR_MAP.items())},
        "armor_models": {str(k): v for k, v in sorted(MODEL_MAP.items())},
        "weapons": {str(k): v for k, v in sorted(WEAPON_MAP.items())},
        "icons": {
            "estrellian": 60130,
            "estrellian_fly": 60131,
            "arbiter": 60132,
            "arbiter_fly": 60133,
            "calamity": 60134,
            "calamity_fly": 60135,
            "lightenna": 60490,
            "poikilos_lightenna": 60491,
            "gonngenn_hermitaur": 60512,
        },
        "special_refs": {
            "arbiter_gl_weapon_id": WEAPON_MAP[21029],
            "arbiter_ex_ticket_item_id": ITEM_MAP[30138],
            "arbiter_head_upgrade_mats": [ITEM_MAP[30137], ITEM_MAP[30136], ITEM_MAP[30135]],
            "arbiter_part_rewards": {str(x): ITEM_MAP[x] for x in (30125, 30126, 30127, 30128, 30129, 30132, 30133)},
        },
    }
    (RECIPES / "id_remap.json").write_text(json.dumps(remap, indent=2) + "\n", encoding="utf-8")

    manifest = {
        "project": "MHOL-pansion",
        "version": "1.5.0",
        "chapter": "Chapter 1",
        "zero_asset_distribution": True,
        "min_recomp_for_de_coexistence": "0.22.4",
        "min_de_version": "6.0.0",
        "sdk_license": "MIT (super-wzk/mhgu-mods)",
        "load_order": [
            "0-mhgu-sdk",
            "mhol-core",
            "mhol-maps",
            "mhol-estrellian",
            "mhol-beetles",
            "mhol-aoi-hermitaur",
        ],
        "modules": [
            {
                "id": "mhol-core",
                "name_en": "MHOL-pansion Core + Palico Gear Runtime (Required)",
                "name_zh": "MHOL-pansion 公共核心 + 随从猫装运行时（必装）",
                "required": True,
                "plugin": "mhol_core.nro",
                "otomo_plugin": "otomo_gear.nro",
                "requires": [],
                "ol_assets": [],
            },
            {
                "id": "mhol-maps",
                "name_en": "Dunes (Night) Stage [m91]",
                "name_zh": "旧沙漠【夜】专属地图 [m91]",
                "required": False,
                "plugin": None,
                "requires": ["mhol-core"],
                "gu_stage_base": "m01",
                "target_stage_id": 91,
                "ol_assets": [],
            },
            {
                "id": "mhol-estrellian",
                "name_en": "Estrellian, Calamity & Arbiter Estrellian (3 Bosses, 33 Weapons, 12 Armor Sets)",
                "name_zh": "星龙 / 祸星龙 / 灭星龙（3 BOSS · 33 武器 · 12 防具 · 联机同步）",
                "required": False,
                "plugin": "mhol_estrellian.nro",
                "requires": ["mhol-core", "mhol-maps"],
                "species": [113, 369, 625, 881, 1137, 1393],
                "quests": [16000101, 16000102, 16000103, 16000104],
                "ol_assets": [
                    "objects/characters/monster/em013/em013.chr",
                    "objects/characters/monster/em013_u01/em013_u01.chr",
                    "objects/characters/monster/em013_u02/em013_u02.chr",
                    "animations/monster/em013/",
                ],
                "supports_lite_textures": True,
            },
            {
                "id": "mhol-beetles",
                "name_en": "Lightenna & Poikilos Lightenna (2 Bosses, 22 Weapons, 8 Armor Sets, Co-op Sync)",
                "name_zh": "电甲虫 & 绯甲虫（2 BOSS · 22 武器 · 8 防具 · 联机与双虫风暴同步）",
                "required": False,
                "plugin": "mhol_beetles.nro",
                "requires": ["mhol-core"],
                "species": [149, 405],
                "quests": [16000201, 16000202, 16000203],
                "ol_assets": [
                    "objects/characters/monster/em049/em049.chr",
                    "objects/characters/monster/em049_u01/em049_u01.chr",
                    "animations/monster/em049/",
                ],
                "supports_lite_textures": True,
            },
            {
                "id": "mhol-aoi-hermitaur",
                "name_en": "Gonngenn Hermitaur (1 Boss + EX, 10 Weapons, 4 Armor Sets, Co-op Sync)",
                "name_zh": "葵盾蟹（1 BOSS 含超特 · 10 武器 · 4 防具 · 联机同步）",
                "required": False,
                "plugin": "mhol_aoi_hermitaur.nro",
                "requires": ["mhol-core"],
                "species": [663],
                "quests": [16000301, 16000302],
                "ol_assets": [
                    "objects/characters/monster/em051/em051.chr",
                    "animations/monster/em051/",
                ],
                "supports_lite_textures": True,
            },
        ],
    }
    (RECIPES / "manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print("OK wrote recipes/id_remap.json & recipes/manifest.json")
    print("Special refs:", json.dumps(remap["special_refs"]))


if __name__ == "__main__":
    main()
