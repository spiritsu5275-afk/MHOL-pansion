# MHOL-pansion v2.0.1 (Chapter 1) — Complete Zero-Asset Build Engine (All 9 Monsters + Anim/FX/Audio + 185 Gear + `ol怪拓展 v1.6` Sync)

Bring iconic **Monster Hunter Online (MHOL)** hunts into **Monster Hunter Generations Ultimate (MHGU v1.4)** on **MHGURecomp (PC/Mobile)**, **Ryujinx/Eden**, and **Nintendo Switch** — with full **host/client multiplayer sync**, **complete English & Chinese localization**, and **zero-conflict coexistence with MHGU Definitive Edition (v6.0.0+) and Frontier/MH4U/MHXR mods**.

> **Zero Copyrighted Game Assets Distributed**: This package contains **only** original Rust plugins (`.nro`), clean-room metadata recipes/specs (`recipes/*.json`), MIT-licensed `0-mhgu-sdk` runtime (optional auto-setup for EN users), and the standalone one-click installer. You must supply your own legitimate local **MHOL 2.0 client** directory during installation.

---

## What's New in v2.0.1 (Estrellian & Doom Estrellian Visual/Butterfly Hotfix)
- **Fixed Starlight / Calamity / Arbiter Butterflies (`em113_01` / `em113_05` / `em113_03`)**:
  - Corrected butterfly scale (`100` → `55`, restoring exact `274.6` radius instead of 1.82× oversized models).
  - Fixed bone ordering (`MH_ROOT`, `BD00`, `WL00`, `WR00`, …), all 15 animation clip slots (`m028_sprint_c` / `m028_attack` / 38f procedural flinch / `m028_intoground_start` / `m028_outground_start`), `0x839` wing-fold scale tracks, and stripped CAF root-travel dash so Estrellian's butterflies fly cleanly around the boss instead of warping off-screen.
- **Fixed Estrellian (`em113_00`) FX Off-by-1 Shift & Blend Mode**:
  - Removed the stray legacy `ring010` layer at index 103 and restored source-alpha blending (`blend=1`) on `em113_00` & `em113_04`, eliminating misplaced dust/sand sprites.
- **Fixed Doom Estrellian & Estrellian Blade Projectile (`NB3flyblade`) + Arbiter Procedural FX**:
  - Resolved `objects/characters/monster/em013/em013_insect.cgf` (real 115-vertex 3D blade mesh, full 270f lifetime) instead of the 2D quad fallback ("shooting pictures"), plus all 5 Arbiter Estrellian procedural FX meshes.
- **Restored Individual Breakable Armor Sub-Groups**: `27` draw groups on `em113_00` / `em113_04`, `30` draw groups + Stage-3 glow materials on `em113_02`.
- **Fast Upgrade from v2.0.0**: Re-running the v2.0.1 installer automatically rebuilds only the updated `mhol-estrellian` monster ARCs while keeping your cached Lightenna, Gonngenn Hermitaur, stage, and 185 gear ARCs intact!
- **Naming Cleanup**: Updated remaining `Aoi Hermitaur` documentation mentions to **Gonngenn Hermitaur** (folder name `mhol-aoi-hermitaur` stays unchanged for seamless upgrades).

## What's New in v2.0 (Complete Feature Parity — One-Shot Full Build!)
- **All 9 Monsters Fully Spawn & Fight with Complete Animations, Combat Tables, FX & Audio** (fixes v1.5.1 monsters not spawning!):
  - Pure-Rust **CryEngine `.caf` → Switch `LMT v67`** animation compiler (with transparent retail MHOL `0xFF 0xFF 0x6D 0x68` envelope decryption!) generating all **`48` / `15` / `60` / `146` / `175` authentic animation clips** across Estrellian (`em113_00`), Doom Estrellian (`em113_04`), Arbiter Estrellian (`em113_02`), 3 companion butterflies (`em113_01/03/05`), Lightenna (`em149_00`), Poikilos Lightenna (`em149_01`), and Gonngenn Hermitaur (`em151_02`).
  - Packs all **135 original author-authored combat tables** (`BDD`, `DTBASE`, `DTTUNE`, `DTBPARTS`, `HAGI×5` remapped `60xxx`, `HDE`, `HTS`, `EMC`, `AREA_*`, `option.lmt`) in a tiny 23 KB clean-room bundle (`recipes/combat_tables.bin.z`).
  - Builds full **FX banks (`PEL`/`EFL`/`MOD`/`MRL`/`TEX`)** for all 6 bosses + all 3 standalone FX ARCs (`arb_soul.arc`, `em149_fx.arc`, `em151_fx.arc`) directly from your local `.ifs` `.dds`/`.cgf` + GU `romfs` (`w00.arc`, `em007_00.arc`).
  - Decodes all **227 retail FSB5 mode=11 MP3 audio waves** directly into Switch Nintendo DSP-ADPCM (`WAVE`/`SBKR`/`SRQR`) using Windows' built-in `msacm32.dll` (zero external `ffmpeg.exe` required!).
- **All 185 Custom Hunter Weapons & Armors Built Locally (`arc/mhol/{est,cal,arb,nby,nbyr,kdx}/*.arc`)**:
  - Retargets MHOL `.chr` (including female `hfur` `RopeEntAttach` head meshes) + `.dds` onto your local GU `romfs` donor bone rigs, with full GU player skin-tone calibration (`ch=4`, `0x1c76e57d=0xa826a57e`, `RS=0x108cf1c2`, `CB2 rim=0`, `alpha=255`).
- **Synced with `ol怪拓展 v1.6`**:
  - Estrellian P63 fixes (authentic 3-stage MHOL hitzones `STAR_HZ`/`CAL_HZ`, aerial knockdown fix, `0x174c0c` friendly-fire blocker, forward-aligned rush/drift/thump hitboxes, `rapidshotData.raps`).
  - Unified minimap silhouettes (`0x61aabc`: `em149→62`, `em151→19`).
  - Gonngenn Hermitaur weapons switched to `auto_model_id` (eliminates `mh3g-monsters` collision) + fixed missing GU font glyphs (`·`→`・`, `；`→`，`).
  - Upgrading from v1.x automatically rebuilds all complete v2.0 monster & gear ARCs!

## Highlights Retained from v1.5 / v1.5.1
- **6 Complete MHOL Palico Armor & Weapon Sets (`otomo_gear.nro`)**: Bundles the Palico gear extension runtime (automatically skipped if `zz-otomo-gear-runtime` is already installed) and synthesizes all **18 Palico ARCs** (Estrellian, Calamity, Arbiter, Lightenna, Poikilos, Gonngenn; IDs `20000–20005`, models `215–220`) directly from your local MHGU `romfs` with zero copyrighted assets distributed and full English/Chinese names + `60xxx` craft materials.
- **Wild-Map Area Transition Fix**: Updated `mhol_estrellian.nro`, `mhol_beetles.nro`, and `mhol_aoi_hermitaur.nro` so all 3 Chapter 1 monster families steer and transition cleanly between zones on wild hunting maps.
- **Map ID Relocated `m80` → `m91` (`91..=99` reserved)**: Moves Dunes (Night) clear of newly published community monster packs using `m80` / `m81` and 3U's `m90` (**0 ID conflicts**).
- **One-Step Direct from `MHO_FullDirectory_Final.rar` & Retail `.ifs`**: Pick `MHO_FullDirectory_Final.rar` (or its folder) directly in the GUI (`Pick .rar...` button)! Auto-extracts only `*.ifs` via 7-Zip / WinRAR / Windows built-in `tar.exe` into a reusable cache and streams CryEngine `.chr` / `.mtl` / `.dds` / `.png` / `.fsb` directly out of retail `.ifs` (`nifs`) archives.
- **Pure-Rust Zero-Cache Synthesis Engine**:
  - Synthesizes custom stage **`m91` (Dunes Night)**, all **9 Chapter 1 quests (`q16000101–q16000302`)**, and all **18 Palico ARCs (`215–220`)** directly from your local MHGU `romfs`.
  - Pure-Rust CryEngine 3 `.chr` → Switch `MOD 0xD4`, `.mtl`/`.dds` (DXT1/3/5/RGBA8) + `.png` → Switch `TEX` (PC **HD 2048px** / Mobile **Lite 512px**), and `FSB5` PCM16 → Switch DSP-ADPCM (`SRQR/SBKR`) converter.
- **Incremental Build State Cache & Live Win32 GUI Diagnostics**: Re-running the installer refreshes plugins & bilingual tables in seconds (override with `--force`).

---

## Included in Chapter 1 (3 Groups / 6 Huntable Bosses + 6 Palico Sets + Custom Stage `m91`)
- **Estrellian / Calamity Estrellian / Arbiter Estrellian** (`mhol-estrellian` + `mhol-maps` Dunes Night `[m91]`): 3 bosses (6 forms), 4 quests (`16000101–16000104`), 38 materials, 12 armor sets, 33 weapons, **3 Palico sets (`20000–20002`)**, full `MRS1` co-op sync.
- **Lightenna & Poikilos Lightenna** (`mhol-beetles`): 2 bosses, 3 quests (`16000201–16000203`, including EX Twin Storm), 21 materials, 8 armor sets, 22 weapons, **2 Palico sets (`20003–20004`)**, full `MRS1` co-op + guest Twin Storm sync.
- **Gonngenn Hermitaur** (`mhol-aoi-hermitaur`): 1 boss (+ EX), 2 quests (`16000301–16000302`), 11 materials, 4 armor sets, 10 weapons, **1 Palico set (`20005`)**, full `MRS1` co-op sync.

---

## Quick Start (English Users — No Manual SDK Setup Required!)
1. Extract this archive anywhere on your PC.
2. Double-click **`mhol-pansion-installer.exe`** (native Windows GUI window — no Python, Rust, or command-line required!).
3. Toggle **English / 简体中文** in the top-right corner, keep **`EN Standalone`** selected, click **Browse...** to select:
   - Your **legitimate local MHOL 2.0 client folder** (`.pak` archives or unpacked folder)
   - Your **MHGURecomp / Ryujinx / Switch SD** folder (with `data/romfs/nativeNX` present for zero-cache quest, `m91` stage & Palico ARC synthesis)
4. Check your desired modules & **PC HD / Mobile Lite** and click **Install / Update MHOL-pansion v2.0**!
   - Automatically installs bundled MIT `0-mhgu-sdk` if missing (preserving newer versions), checks **MHGU Definitive Edition** (`MHGURecomp >= v0.22.4` + `DE >= v6.0.0`), and writes a clean `load_order.txt`.

### CLI Usage (Power Users / Automation)
```powershell
.\mhol-pansion-installer.exe --lang en --mode en-standalone --ol-client "D:\MHOL" --gu-dir "D:\MHGURecomp" --modules all --quality hd
```
Optional flags: `--quality lite` (512px textures for Mobile/Switch), `--force` (rebuild cached ARCs), `--local-asset-cache <PATH>` (developer fast-path retargeting).

---

## Global Conflict-Free ID Charter (Shared Between EN & CN)
Both English and Chinese editions share **100% identical binaries, IDs, saves, and multiplayer protocol**:
- **Custom Stage**: `m91` (Dunes Night — relocated away from MH4U `m60..69`, Frontier `m70..79`, community mods `m80..81`, and 3U `m90`)
- **Quests**: `16000101–16000302` (reserved `16000000–16999999`)
- **UI Icons (`u32`)**: `60130–60512` (legacy `u8` slots cleared to avoid MHGU-DE `196–244`)
- **Items**: `60100–60310` · **Armor Series/Models**: `60010–60053` · **Weapons**: `55100–55309` · **Palico Sets**: `20000–20005` (models `215–220`)

> **Upgrading from older standalone CN/EN test builds**: Unequip legacy Estrellian / Lightenna / Gonngenn gear and disable old `estrellian`, `zz-em149-beetles`, `zz-em151-crabs`, `zz-em151-aoi-hermitaur` folders before enabling MHOL-pansion.

## Credits & License
- **MHOL-pansion** original code, installer & recipes: **CC BY-NC-SA 4.0** (`Copyright (c) 2026 zeph (knivesphere)`) — non-commercial use only; keep attribution and share alike (`LICENSE`).
- Bundles MIT-licensed `0-mhgu-sdk` runtime (`recipes/runtime/0-mhgu-sdk/LICENSE-MIT.txt`, copyright `super-wzk` and `mhgu-mods` contributors).
