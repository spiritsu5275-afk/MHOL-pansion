# MHOL-pansion v1.4 (Chapter 1) — One-Step Direct `.rar` / `.ifs` Zero-Asset Installer

Bring iconic **Monster Hunter Online (MHOL)** hunts into **Monster Hunter Generations Ultimate (MHGU v1.4)** on **MHGURecomp (PC/Mobile)**, **Ryujinx/Eden**, and **Nintendo Switch** — with full **host/client multiplayer sync**, **complete English & Chinese localization**, and **zero-conflict coexistence with MHGU Definitive Edition (v6.0.0+) and Frontier/MH4U/MHXR mods**.

> **Zero Copyrighted Game Assets Distributed**: This package contains **only** original Rust plugins (`.nro`), clean-room metadata recipes/specs (`recipes/*.json`), MIT-licensed `0-mhgu-sdk` runtime (optional auto-setup for EN users), and the standalone one-click installer. You must supply your own legitimate local **MHOL 2.0 client** directory during installation.

---

## What's New in v1.4
- **One-Step Direct from `MHO_FullDirectory_Final.rar`**: Pick `MHO_FullDirectory_Final.rar` (or its folder) directly in the GUI (`Pick .rar...` button)! Auto-extracts only `*.ifs` via 7-Zip / WinRAR / Windows built-in `tar.exe` into a reusable cache (optional `Clean .ifs cache` / `--clean-rar-cache`), fixes real CryEngine `CryTek v0x0745` 20-byte chunk parsing for all 9 real MHOL monsters, and runs on a background thread so the GUI stays 100% responsive.
- **Pure-Rust Zero-Unpack Retail MHOL 2.0 `.ifs` (`nifs`) Reader**: Streams directly from `Bin\Client\IIPS\iipsdownload\base_*.ifs` / `high_*.ifs` / `patch_*.ifs` (no `ifs2.dll`, no 20 GB unpacking required!). Fixed real MHOL 2.0 asset paths (`em013a.chr`, `em049.chr`, `em010_u02.chr`) and added clear detection for unextracted `MHO_FullDirectory_Final.rar`.
- **Pure-Rust Zero-Cache Synthesis Engine**:
  - Synthesizes custom stage **`m80` (Dunes Night)** directly from your local MHGU `romfs` (`m01n`/`m01`).
  - Synthesizes all **9 Chapter 1 quests (`q16000101–q16000302`)** directly from your local vanilla MHGU quest templates (`recipes/quests_spec.json` — zero Capcom text/binary redistribution, 7-language GMD, cleared legacy `u8` icons, remapped `60xxx` REM rewards).
  - Pure-Rust CryEngine 3 `.chr` → Switch `MOD 0xD4`, `.mtl`/`.dds` (DXT1/3/5/RGBA8) + `.png` → Switch `TEX` (with PC **HD 2048px** / Mobile **Lite 512px** downsampling), and `FSB5` PCM16 → Switch Nintendo DSP-ADPCM (`SRQR/SBKR`) converter (`recipes/monsters_spec.json`).
- **Incremental Build State Cache**: Re-running the installer refreshes plugins & bilingual tables instantly without re-converting unchanged assets (override with **Force rebuild assets** / `--force`).
- **Native Win32 GUI Live Platform Diagnostics**: Shows detected platform (`MHGURecomp` / `Ryujinx` / `Switch`), `romfs`, `Forge`, `0-mhgu-sdk`, and `MHGU-DE` status directly in the window.
- **Pluggable PAK Decryption Config**: Unencrypted CryEngine `.pak` archives and unpacked client folders work out of the box; optional local `pak_decrypt.json` hook supported (zero proprietary keys bundled).

---

## Included in Chapter 1 (3 Groups / 6 Huntable Bosses + Custom Stage `m80`)
- **Estrellian / Calamity Estrellian / Arbiter Estrellian** (`mhol-estrellian` + `mhol-maps` Dunes Night `[m80]`): 3 bosses (6 forms), 4 quests (`16000101–16000104`), 38 materials, 12 armor sets, 33 weapons, full `MRS1` co-op sync.
- **Lightenna & Poikilos Lightenna** (`mhol-beetles`): 2 bosses, 3 quests (`16000201–16000203`, including EX Twin Storm), 21 materials, 8 armor sets, 22 weapons, full `MRS1` co-op + guest Twin Storm sync.
- **Gonngenn Hermitaur** (`mhol-aoi-hermitaur`): 1 boss (+ EX), 2 quests (`16000301–16000302`), 11 materials, 4 armor sets, 10 weapons, full `MRS1` co-op sync.

---

## Quick Start (English Users — No Manual SDK Setup Required!)
1. Extract this archive anywhere on your PC.
2. Double-click **`mhol-pansion-installer.exe`** (native Windows GUI window — no Python, Rust, or command-line required!).
3. Toggle **English / 简体中文** in the top-right corner, keep **`EN Standalone`** selected, click **Browse...** to select:
   - Your **legitimate local MHOL 2.0 client folder** (`.pak` archives or unpacked folder)
   - Your **MHGURecomp / Ryujinx / Switch SD** folder (with `data/romfs/nativeNX` present for zero-cache quest & `m80` stage synthesis)
4. Check your desired modules & **PC HD / Mobile Lite** and click **Install / Update MHOL-pansion v1.2**!
   - Automatically installs bundled MIT `0-mhgu-sdk` if missing (preserving newer versions), checks **MHGU Definitive Edition** (`MHGURecomp >= v0.22.4` + `DE >= v6.0.0`), and writes a clean `load_order.txt`.

### CLI Usage (Power Users / Automation)
```powershell
.\mhol-pansion-installer.exe --lang en --mode en-standalone --ol-client "D:\MHOL" --gu-dir "D:\MHGURecomp" --modules all --quality hd
```
Optional flags: `--quality lite` (512px textures for Mobile/Switch), `--force` (rebuild cached ARCs), `--local-asset-cache <PATH>` (developer fast-path retargeting).

---

## Global Conflict-Free ID Charter (Shared Between EN & CN)
Both English and Chinese editions share **100% identical binaries, IDs, saves, and multiplayer protocol**:
- **Custom Stage**: `m80` (Dunes Night — relocated away from MH4U `m60..69` and Frontier `m70..79`)
- **Quests**: `16000101–16000302` (reserved `16000000–16999999`)
- **UI Icons (`u32`)**: `60130–60512` (legacy `u8` slots cleared to avoid MHGU-DE `196–244`)
- **Items**: `60100–60310` · **Armor Series/Models**: `60010–60053` · **Weapons**: `55100–55309`

> **Upgrading from older standalone CN/EN test builds**: Unequip legacy Estrellian / Lightenna / Gonngenn gear and disable old `estrellian`, `zz-em149-beetles`, `zz-em151-crabs`, `zz-em151-aoi-hermitaur` folders before enabling MHOL-pansion.

## Credits & License
- **MHOL-pansion** original code, installer & recipes: **CC BY-NC-SA 4.0** (`Copyright (c) 2026 zeph (knivesphere)`) — non-commercial use only; keep attribution and share alike (`LICENSE`).
- Bundles MIT-licensed `0-mhgu-sdk` runtime (`recipes/runtime/0-mhgu-sdk/LICENSE-MIT.txt`, copyright `super-wzk` and `mhgu-mods` contributors).
