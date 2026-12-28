# MHOL-pansion (Chapter 1 — v2.0.1)

> **A modular, zero-asset *Monster Hunter Online (MHOL)* expansion for *Monster Hunter Generations Ultimate (MHGU v1.4)* on MHGURecomp (PC / Mobile), Ryujinx / Eden, and Nintendo Switch.**

[![Release](https://img.shields.io/github/v/release/spiritsu5275-afk/MHOL-pansion?label=Latest%20Release)](https://github.com/spiritsu5275-afk/MHOL-pansion/releases)
[![MHGU-DE Coexistence](https://img.shields.io/badge/MHGU--DE-v6.0.0%2B%20Compatible-brightgreen)](#coexistence-with-mhgu-definitive-edition-de)
[![Multiplayer](https://img.shields.io/badge/Multiplayer-Full%20Co--op%20Sync-blue)](#included-content-chapter-1)
[![Zero-Asset](https://img.shields.io/badge/Distribution-Zero%20Copyrighted%20Assets-informational)](#zero-copyrighted-asset-policy)
[![License: CC BY-NC-SA 4.0](https://img.shields.io/badge/License-CC_BY--NC--SA_4.0-lightgrey.svg)](https://creativecommons.org/licenses/by-nc-sa/4.0/)

**Author / 原创作者**: `zeph` (`knivesphere`)

[English Installation Guide (this page)](#installation-guide) · [简体中文说明 (README_CN.md)](README_CN.md) · [Global ID Charter](registry/ids.toml)

---

## Highlights
- **v2.0.1 Estrellian & Doom Estrellian Hotfix** (auto-rebuilds Estrellian monster ARCs when upgrading from v2.0.0 while keeping cached Lightenna, Gonngenn Hermitaur, and gear ARCs):
  - Fixed **companion butterflies (`em113_01` / `em113_03` / `em113_05`)**: corrected model scale (`100` → `55`, matching exact `274.6` radius), exact 29-bone hurtbox order (`MH_ROOT`, `BD00`, `WL00`, `WR00`, …), all 15 clip slots + `0x839` wing-fold scale tracks + stripped root travel so Estrellian's butterflies stay cleanly in formation instead of warping off-screen or appearing oversized.
  - Fixed **Estrellian (`em113_00`) FX bank off-by-1 shift & blend mode**: removed the extra legacy `ring010` layer at index 103, matched `impact_ring`, and restored source-alpha blending (`blend=1`) on `em113_00`/`em113_04` (eliminating misplaced dust/sand sprites).
  - Fixed **Doom Estrellian & Estrellian butterfly blade projectile (`NB3flyblade`) + Arbiter Estrellian procedural FX**: resolved `em013_insect.cgf` (115-vertex 3D blade mesh with full 270f lifetime instead of 2D quad fallback) and all 5 Arbiter procedural FX volumes (`howl_wavefront`, `blow_mantle`, `tail_214`, `nova_boundary`).
  - Restored full **breakable armor sub-groups** (`27` groups on `em113_00`/`em113_04`, `30` groups + Stage-3 glow materials on `em113_02`).
- **v2.0 Complete Zero-Asset One-Shot Build Engine** — builds **100% of the playable mod directly from your legitimate local `MHO_FullDirectory_Final.rar` (`.ifs`) + local MHGU `romfs`**:
  - **All 9 Monster ARCs** (`em113_00..05`, `em149_00..01`, `em151_02`): exact pruned skeletons (`149`/`29`/`39`/`44` bones), full multi-group skinned `MOD 0xD4` + severed tails, **real CryEngine `.caf` → Switch `LMT v67` animations** (`48`/`15`/`60`/`146`/`175` clips), all **135 original combat tables** (`BDD`, `DTBASE`, `DTTUNE`, `DTBPARTS`, `HAGI×5` remapped `60xxx`, `HDE`, `HTS`, `EMC`, `AREA_*`), full **FX banks (`PEL`/`EFL`)** + `arb_soul.arc`/`em149_fx.arc`/`em151_fx.arc`, and **all 227 authentic FSB5 MP3 → Switch DSP-ADPCM audio waves** decoded natively via Windows `msacm32.dll` (zero external `ffmpeg.exe` required!).
  - **All 185 Custom Hunter Weapons & Armors (`arc/mhol/{est,cal,arb,nby,nbyr,kdx}/*.arc`)**: built locally from `.ifs` `.chr` (including female `hfur` head attachments) + `.dds` + GU donor bone rigs, with full GU player dynamic skin-tone calibration (`ch=4`, `RS=0x108cf1c2`, `CB2 rim=0`, `alpha=255`).
  - **Synced with `ol怪拓展 v1.6`**: Estrellian P63 fixes (authentic 3-stage MHOL hitzones `STAR_HZ`/`CAL_HZ`, aerial knockdown fix, friendly-fire blocker `0x174c0c`, forward-aligned rush/drift/thump hitboxes, `rapidshotData.raps`), unified minimap silhouettes (`0x61aabc`: `em149→62`, `em151→19`), Gonngenn Hermitaur weapon `auto_model_id` (zero `mh3g-monsters` conflict) & GU font glyph cleanup, plus all 6 Palico sets (`20000–20005`), Dunes Night `m91`, and all 9 quests (`16000101–16000302`).
- **One-Click Native Windows GUI Installer** (`mhol-pansion-installer.exe`) — **no manual SDK setup, no Python, no Rust, no ffmpeg, no command line required** for English players!
- **Automatic `0-mhgu-sdk` Setup (EN Standalone Mode)** — automatically deploys the bundled MIT-licensed `0-mhgu-sdk` runtime if missing, checks **MHGU Definitive Edition** compatibility, and writes a clean `load_order.txt` without breaking your other mods.
- **100% Identical EN & CN Binaries** — English and Chinese players share the exact same `.nro` plugins, global IDs, save compatibility, and cross-region online multiplayer (`MRS1` netcode).
- **Zero-Conflict Coexistence** — verified side-by-side against **MHGU Definitive Edition (v6.0.0+)**, **Frontier**, **MH4G**, **MHXR**, `em129`/`elzelion`, and utility mods (**0 ID conflicts**, Dunes Night relocated to **`m91`**).
- **6 Complete MHOL Palico Armor & Weapon Sets Included (v1.5)** — bundles `otomo_gear.nro` (auto-skipped if `zz-otomo-gear-runtime` is already present) and synthesizes all **18 Palico ARCs** (Estrellian, Calamity, Arbiter, Lightenna, Poikilos, Gonngenn; IDs `20000–20005`, models `215–220`) directly from your local MHGU `romfs` with zero copyrighted asset redistribution!
- **Wild-Map Area Transition Fix (v1.5)** — all 3 Chapter 1 monster families (`mhol_estrellian.nro`, `mhol_beetles.nro`, `mhol_aoi_hermitaur.nro`) now steer and transition smoothly between zones on wild hunting maps.
- **One-Step Direct from `MHO_FullDirectory_Final.rar` (Zero Manual Extraction!)** — just pick `MHO_FullDirectory_Final.rar` (or the folder containing it) in the GUI! Automatically extracts only `*.ifs` via 7-Zip / WinRAR / Windows built-in `tar.exe` into a reusable cache, streams CryEngine `.chr` / `.mtl` / `.dds` / `.png` / `.fsb` assets directly out of retail Tencent IIPS `.ifs` archives (no `ifs2.dll` needed!), and synthesizes `m91` + all 9 quests + 18 Palico ARCs directly from your local MHGU `romfs`.
- **PC HD & Mobile/Switch Lite Profiles** — switch between full **2048px HD** textures and **512px Lite** textures for low-VRAM devices, with incremental caching for instant plugin updates.

---

## Included Content (Chapter 1)

| Module | Monsters Included | Custom Stage | Quests (IDs) | Gear & Materials | Co-op Sync |
| :--- | :--- | :--- | :--- | :--- | :---: |
| **`mhol-estrellian`** | **Estrellian**, **Calamity Estrellian**, **Arbiter Estrellian** *(+ 3 butterfly forms)* | **`m91` Dunes (Night)** (`mhol-maps`) | 4 Quests (`16000101–16000104`, G★3 / G★4 / EX) | 38 Materials · 12 Armor Sets · 33 Weapons · **3 Palico Sets** | Full `MRS1` |
| **`mhol-beetles`** | **Lightenna**, **Poikilos Lightenna** | Native Maps | 3 Quests (`16000201–16000203`, G★3 / G★4 / EX Twin Storm) | 21 Materials · 8 Armor Sets · 22 Weapons · **2 Palico Sets** | Full `MRS1` + Guest Twin Storm |
| **`mhol-aoi-hermitaur`** | **Gonngenn Hermitaur** | Native Maps | 2 Quests (`16000301–16000302`, G★3 / EX) | 11 Materials · 4 Armor Sets · 10 Weapons · **1 Palico Set** | Full `MRS1` |

*All 24 custom hunter armor sets follow GU native hair-occlusion (`0x28715c` chained hook reading live `helm + 0x1380`, supporting male/female, 30 hairstyles, Hide Helm, and Prowler) and dynamic player skin-tone calibration (`ch=4`). All 6 Palico armor & weapon sets (`20000–20005`, models `215–220`) are powered by the bundled `otomo_gear.nro` runtime.*

---

## Prerequisites (What You Need)

1. **A working MHGU v1.4 setup** on one of:
   - **MHGURecomp** (PC / Mobile — recommended; use **v0.22.4+** if playing alongside **MHGU Definitive Edition v6.0.0+**) with **MHGU-Forge** enabled.
   - **Ryujinx / Eden** emulator (`mods/contents/0100770008dd8000` + MHGU-Forge).
   - **Nintendo Switch** (Atmosphère `atmosphere/contents/0100770008dd8000` + MHGU-Forge).
2. **Your own legitimate local *Monster Hunter Online (MHOL 2.0)* client** — any of the following works in **one step**:
   - **Directly select `MHO_FullDirectory_Final.rar`** (15 GB archive, e.g. from archive.org — **you do NOT need to manually extract the `.rar` or unpack `.ifs`!** The installer extracts only `*.ifs` automatically using 7-Zip, WinRAR, or Windows 10/11's built-in `tar.exe`), **OR**
   - An already extracted retail MHOL 2.0 folder (`Bin\Client\IIPS\iipsdownload\base_000*.ifs`), **OR**
   - An already unpacked MHOL directory (`objects/characters/monster/...`).
   > This project distributes **zero** copyrighted Capcom or Tencent MHOL game assets. Everything is converted locally on your PC.
3. **MHGU local `romfs`** (`<MHGURecomp>/data/romfs/nativeNX`) — already present in standard MHGURecomp installations; used locally to synthesize stage `m91`, quest templates, and all 18 Palico gear ARCs.

---

## Installation Guide

### Method 1: One-Click GUI Installer (Recommended for Most Players)

1. **Download the latest release** from the [GitHub Releases](https://github.com/spiritsu5275-afk/MHOL-pansion/releases) page:
   - Download **`MHOL-pansion-2.0-ZeroAsset-Installer.zip`** (optionally verify with `.zip.sha256`).
2. **Extract the `.zip`** to any convenient folder on your PC (e.g., `D:\Tools\MHOL-pansion-2.0\`).
   - Make sure `mhol-pansion-installer.exe` stays next to the `recipes\` folder.
3. **Double-click `mhol-pansion-installer.exe`** to open the native Windows installer window.
4. **Choose your language & install mode**:
   - Click **English** (or **简体中文**) in the top-right corner at any time.
   - **English players**: keep **`EN Standalone`** selected. This automatically installs the bundled MIT-licensed `0-mhgu-sdk` if you do not have it yet, checks for **MHGU Definitive Edition**, and sorts `load_order.txt`.
   - **Chinese community players (existing SDK users)**: choose **`CN Ecosystem`** to install only `mhol-*` content modules without touching your existing `0-mhgu-sdk`.
5. **Select your folders**:
   - **Legitimate Local MHOL 2.0 Client**: click **`Pick .rar...`** to select `MHO_FullDirectory_Final.rar` directly, OR click **`Folder...`** to select the folder containing it (or an already extracted `.ifs` / unpacked directory).
   - **Target MHGU Folder**: click **Browse...** and pick your **MHGURecomp root folder** (the folder containing `mhgurecomp.exe` and `mods\`), or your Ryujinx/Switch mods directory.
   - Check the **Status line** underneath — it immediately confirms your detected platform (`MhguRecomp` / `EmulatorModsDir` / `SwitchAtmosphere`), `romfs`, `Forge`, `SDK`, and `MHGU-DE` status.
6. **Pick modules & texture profile**:
   - Check the monsters you want (**Estrellian family**, **Lightenna & Poikilos Lightenna**, **Gonngenn Hermitaur**). `mhol-core` (with `otomo_gear.nro`) and `mhol-maps` (`m91`) are managed automatically as dependencies.
   - Select **PC High-Res (HD)** for desktop PCs, or **Mobile / Switch (Lite)** for lower VRAM usage (`512px` textures).
7. **Click `Install / Update MHOL-pansion v2.0`**:
   - Runs in a background thread so the window stays responsive while showing live progress logs (first run from `.rar` takes ~2–3 minutes; future runs hit the cache in seconds! Optionally check **`Clean .ifs cache`** to remove temporary extracted `.ifs` files after install).
   - Watch the live log complete all 5 steps (`[1/5]` client verification → `[2/5]` coexistence check → `[3/5]` SDK check → `[4/5]` plugin/table/stage/quest/monster synthesis → `[5/5]` `load_order.txt` update).
8. **Launch MHGU!**
   - Open the **Hunters Hub** (G★3 / G★4 / EX tabs) to accept the new MHOL quests and forge the new weapons & armor at the Smithy.

---

### Method 2: Command-Line (CLI) / Automated Install

For scripted installs, Steam Deck / Proton, or power users:

```powershell
# English Standalone (auto-provisions MIT 0-mhgu-sdk + sorts load_order.txt)
.\mhol-pansion-installer.exe `
  --lang en `
  --mode en-standalone `
  --ol-client "D:\MHOL" `
  --gu-dir "D:\MHGURecomp" `
  --modules all `
  --quality hd
```

#### Useful CLI Options
| Flag | Description |
| :--- | :--- |
| `--wizard` | Launch the interactive bilingual terminal wizard instead of the GUI. |
| `--lang <en\|zh>` | Set output language (`en` default). |
| `--mode <en-standalone\|cn>` | `en-standalone` auto-deploys MIT `0-mhgu-sdk` if missing; `cn` preserves existing SDK. |
| `--ol-client <PATH>` | Path to your legitimate local MHOL 2.0 client directory (**required**). |
| `--gu-dir <PATH>` | Path to MHGURecomp root, Ryujinx mods folder, or Switch SD root (**required**). |
| `--modules <LIST\|all>` | `all` (default) or comma-separated subset: `estrellian`, `beetles`, `aoi`. |
| `--quality <hd\|lite>` | `hd` (PC 2048px, default) or `lite` (Mobile/Switch 512px). |
| `--force` | Force full asset rebuild instead of reusing the incremental build cache. |
| `--clean-rar-cache` | Delete temporary `.mhol-ifs-cache/` after installing from a `.rar` archive. |
| `--help` | Show full CLI usage. |

---

## Coexistence with MHGU Definitive Edition (DE)

MHOL-pansion is designed from the ground up to run alongside **MHGU Definitive Edition**:
- Requires **MHGURecomp ≥ v0.22.4** and **MHGU Definitive Edition ≥ v6.0.0**.
- All monster UI icons use SDK `u32` IDs (`60130–60512`) and clear legacy `u8` icon slots, completely avoiding DE's custom `196–244` icon atlas.
- All quests (`16000101–16000302`), items (`60100–60310`), armor (`60010–60053`), weapons (`55100–55309`), Palico sets (`20000–20005` / models `215–220`), and custom stage (`m91`) are locked in conflict-free ranges verified against DE, Frontier, MH4G, MHXR, and community monster packs.
- Your `mods/load_order.txt` is automatically maintained in safe order while preserving all of your existing mods:
  ```text
  0-mhgu-sdk
  <your existing mods: Forge, MHGU-Definitive-Edition, Frontier, etc.>
  mhol-core
  mhol-maps
  mhol-estrellian
  mhol-beetles
  mhol-aoi-hermitaur
  ```

---

## Upgrading from Older Standalone Test Builds

If you previously installed older standalone Chinese or English test releases (`estrellian`, `zz-em149-beetles`, `zz-em151-crabs`, `zz-em151-aoi-hermitaur`):
1. Launch MHGU and **unequip** all legacy Estrellian, Lightenna, Poikilos Lightenna, and Gonngenn Hermitaur weapons and armor, then save.
2. Disable or remove those legacy mod folders from your `mods/` directory.
3. Run **`mhol-pansion-installer.exe`** to install the unified conflict-free MHOL-pansion modules.

---

## Troubleshooting & FAQ

- **"Legitimate MHOL client verification failed — missing required source assets"**
  - Make sure you extracted `MHO_FullDirectory_Final.rar` first so that `Bin\Client\IIPS\iipsdownload\base_000*.ifs` exists (a patch-only folder with only `patch_*.ifs` does not contain the base monster files).
  - You do **not** need to unpack the `.ifs` archives — v1.3 streams directly from retail `.ifs` (`nifs`) files!
  - If using an unpacked client folder, verify it contains `objects/characters/monster/em013/em013a.chr`, `em049/em049.chr`, and `em010_u02/em010_u02.chr`.
- **"Forge folder not found in mods/"**
  - MHGU-Forge is required to load `.nro` plugins (`0-mhgu-sdk` and `mhol_*.nro`). Enable MHGU-Forge in your MHGURecomp / emulator / Switch setup.
- **Updating to a newer MHOL-pansion version**
  - Simply extract the new release and run `mhol-pansion-installer.exe` again. The incremental state cache skips unchanged heavy assets and refreshes plugins & bilingual tables in seconds. Check **Force rebuild assets** (or pass `--force`) if you switch between `HD` and `Lite` or want a clean rebuild.
- **Online Co-op Requirement**
  - Both Host and Guest must install the same MHOL-pansion modules (EN and CN players can play together seamlessly because both use the exact same binaries and IDs).

---

## Global Conflict-Free ID Charter

Full specification in [`registry/ids.toml`](registry/ids.toml):
- **Custom Map**: `m91` (`91..=99` reserved — relocated from `m61`/`m80` to avoid MH4U `60..69`, Frontier `70..79`, community mods `80..81`, and 3U `90`)
- **Quests**: `16000101–16000302` (`16000000..=16999999` reserved)
- **UI Icons (`u32`)**: `60130–60512` (`60000..=61999` reserved)
- **Items**: `60100–60310` (`60000..=64999` reserved)
- **Armor Series & Models**: `60010–60053` (`60000..=62999` reserved)
- **Weapons (SDK Global ID)**: `55100–55309` (`55000..=62999` reserved)
- **Palico Armor & Weapons (`otomo_gear.nro`)**: IDs `20000–20005`, models `215–220` (`215..=249` custom range)

---

## Building from Source (Developers)

This repository contains the complete source code for the Rust installer (`installer/`) and all 5 Forge `.nro` plugins (`plugins/mhol-core`, `mhol-otomo-gear`, `mhol-estrellian`, `mhol-beetles`, `mhol-aoi-hermitaur`), plus verification scripts (`tools/`).

1. Clone [`super-wzk/mhgu-mods`](https://github.com/super-wzk/mhgu-mods) locally and point the `mhgu-resource` / `mhgu-sdk` path dependencies in `Cargo.toml` to your local clone.
2. Build the installer:
   ```powershell
   cargo build --manifest-path installer/Cargo.toml --release
   ```
3. Build each `.nro` plugin using `cargo forge build --release`.

---

## Zero Copyrighted Asset Policy

- This repository and its releases contain **only** original Rust code, clean-room JSON metadata/localization recipes, and the MIT-licensed `0-mhgu-sdk` runtime (in release bundles).
- **No** Capcom MHGU assets and **no** Tencent MHOL assets (`.arc`, `.dds`, `.tex`, `.mod`, `.lmt`, `.chr`, `.cgf`, `.caf`, `.fsb`, `.pak`, etc.) are hosted or redistributed here.

## Credits & License

[![License: CC BY-NC-SA 4.0](https://img.shields.io/badge/License-CC_BY--NC--SA_4.0-lightgrey.svg)](https://creativecommons.org/licenses/by-nc-sa/4.0/)

All original code, installer sources, metadata recipes, and documentation in **MHOL-pansion** are licensed under **[Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International (CC BY-NC-SA 4.0)](LICENSE)** — Copyright (c) 2026 **`zeph` (`knivesphere`)**:
- **Allowed**: Free personal use, learning, modding, contributing features, and submitting PRs.
- **Required (`BY` + `SA`)**: Retain attribution to **`zeph` (`knivesphere`)** and a link to this repository; publicly distributed derivatives must also be open-sourced under **CC BY-NC-SA 4.0**.
- **Strictly Prohibited (`NC`)**: Any commercial use, resale, paid modpacks, paid tutorials, or paywalled/donation-gated downloads (Patreon / Ko-fi / Afdian / paid groups / storefronts), as well as stripping author attribution.

### Upstream Acknowledgements
- [**`0-mhgu-sdk`** / **`mhgu-resource`**](https://github.com/super-wzk/mhgu-mods) (`super-wzk` and contributors): MIT License (bundled runtime retains its original `LICENSE-MIT.txt`).
- [**`forge-rs` / `mhgu-forge`**](https://github.com/Fexty12573/forge-rs) (`Fexty12573`): Switch 1.4 `.nro` plugin toolchain.
- [**`MHGURecomp`**](https://github.com/morerokk/MHGURecomp) (`morerokk` and community contributors): *Monster Hunter Generations Ultimate* native PC port.
