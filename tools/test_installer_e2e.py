"""End-to-end integration tests for mhol-pansion-installer.exe:
1. Rejects missing/fake MHOL client (zero-asset compliance gate).
2. EN Standalone mode: stream-indexes CryEngine .pak archive, detects MHGU-DE,
   auto-provisions MIT 0-mhgu-sdk, deploys all 4 remapped NROs & 89 bilingual tables,
   and writes safe load_order.txt preserving existing mods.
3. CN Ecosystem mode: verifies unpacked MHOL client, preserves existing user 0-mhgu-sdk,
   and deploys content-only modules cleanly.
"""
import json
import shutil
import subprocess
import tempfile
from pathlib import Path
from zipfile import ZipFile, ZIP_STORED

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "mhol-pansion-installer.exe"
RECIPES = ROOT / "recipes"


def run_inst(*args):
    return subprocess.run(
        [str(EXE), *args],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )


def test_reject_invalid_client(tmp: Path):
    fake_ol = tmp / "fake_ol"
    fake_gu = tmp / "gu_reject"
    fake_ol.mkdir()
    (fake_gu / "mods").mkdir(parents=True)
    (fake_gu / "mhgurecomp.exe").write_bytes(b"MZ")
    r = run_inst(
        "--lang", "en",
        "--mode", "en-standalone",
        "--ol-client", str(fake_ol),
        "--gu-dir", str(fake_gu),
        "--recipes", str(RECIPES),
    )
    assert r.returncode != 0, f"Expected failure for fake client, got 0:\n{r.stdout}"
    assert "verification failed" in r.stdout.lower(), r.stdout
    print("PASS [E2E-1] Rejected fake/missing MHOL client (legal ownership gate active)")


def test_en_standalone_pak_and_de_coexist(tmp: Path):
    # Create mock legitimate CryEngine .pak client (standard ZIP EOCD/CD)
    ol_pak_dir = tmp / "ol_pak_client" / "GameData"
    ol_pak_dir.mkdir(parents=True)
    with ZipFile(ol_pak_dir / "Objects_Monster.pak", "w", compression=ZIP_STORED) as zf:
        for rel in (
            "objects/characters/monster/em013/em013a.chr",
            "objects/characters/monster/em013/em013_skeleton.chr",
            "objects/characters/monster/em013_u01/em013_hair_diff.dds",
            "objects/characters/monster/em049/em049.chr",
            "objects/characters/monster/em049/em049_skeleton.chr",
            "objects/characters/monster/em049_u01/em049_u01_uvmap2.dds",
            "objects/characters/monster/em010_u02/em010_u02.chr",
        ):
            zf.writestr(rel, b"CryTek")

    # Create mock MHGURecomp with MHGU-DE installed, NO 0-mhgu-sdk yet
    gu_dir = tmp / "gu_en_recomp"
    (gu_dir / "data/romfs/nativeNX").mkdir(parents=True)
    (gu_dir / "mhgurecomp.exe").write_bytes(b"MZ")
    (gu_dir / "mods/Forge").mkdir(parents=True)
    (gu_dir / "mods/MHGU-Definitive-Edition/romfs/nativeNX/mhgu_de").mkdir(parents=True)
    (gu_dir / "mods/load_order.txt").write_text("Forge\nMHGU-Definitive-Edition\n", encoding="utf-8")

    r = run_inst(
        "--lang", "en",
        "--mode", "en-standalone",
        "--ol-client", str(tmp / "ol_pak_client"),
        "--gu-dir", str(gu_dir),
        "--recipes", str(RECIPES),
        "--modules", "all",
        "--quality", "hd",
    )
    assert r.returncode == 0, f"EN install failed:\n{r.stdout}"
    assert "MHGU Definitive Edition detected" in r.stdout, r.stdout
    assert "Auto-installed bundled 0-mhgu-sdk" in r.stdout, r.stdout

    # Verify MIT SDK + 4 NROs + load_order.txt topology
    assert (gu_dir / "mods/0-mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro").is_file()
    assert (gu_dir / "mods/0-mhgu-sdk/LICENSE-MIT.txt").is_file()
    for mod, nro in (
        ("mhol-core", "mhol_core.nro"),
        ("mhol-estrellian", "mhol_estrellian.nro"),
        ("mhol-beetles", "mhol_beetles.nro"),
        ("mhol-aoi-hermitaur", "mhol_aoi_hermitaur.nro"),
    ):
        assert (gu_dir / f"mods/{mod}/romfs/nativeNX/plugins/{nro}").is_file(), mod
    assert (gu_dir / "mods/mhol-maps/romfs/nativeNX").is_dir()

    lo = [l.strip() for l in (gu_dir / "mods/load_order.txt").read_text("utf-8").splitlines() if l.strip() and not l.startswith("#")]
    assert lo[0] == "0-mhgu-sdk", lo
    assert "MHGU-Definitive-Edition" in lo, lo
    assert lo.index("mhol-core") < lo.index("mhol-maps") < lo.index("mhol-estrellian"), lo
    assert (gu_dir / "mods/mhol-core/romfs/nativeNX/plugins/otomo_gear.nro").is_file()
    state = json.loads((gu_dir / "mods/mhol-core/.mhol-pansion-state.json").read_text("utf-8"))
    assert state["version"] == "1.5.1" and state["mode"] == "EnStandalone"
    print("PASS [E2E-2] EN Standalone (.pak stream index + DE detect + auto MIT SDK + load_order)")


def test_cn_ecosystem_unpacked_preserves_sdk(tmp: Path):
    ol_unpacked = tmp / "ol_unpacked/Backups/Rebuild_20261212/raw"
    for rel in (
        "objects/characters/monster/em049/em049.chr",
        "objects/characters/monster/em049/em049_skeleton.chr",
        "objects/characters/monster/em049_u01/em049_u01_uvmap2.dds",
        "objects/characters/monster/em010_u02/em010_u02.chr",
    ):
        p = ol_unpacked / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(b"CryTek")

    gu_cn = tmp / "gu_cn_recomp"
    sdk_file = gu_cn / "mods/0-mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro"
    sdk_file.parent.mkdir(parents=True)
    (gu_cn / "mhgurecomp.exe").write_bytes(b"MZ")
    sdk_file.write_bytes(b"USER_CUSTOM_NEWER_SDK")
    (gu_cn / "mods/load_order.txt").write_text("0-mhgu-sdk\n1-frontier-weapons\n", encoding="utf-8")

    r = run_inst(
        "--lang", "zh",
        "--mode", "cn",
        "--ol-client", str(tmp / "ol_unpacked"),
        "--gu-dir", str(gu_cn),
        "--recipes", str(RECIPES),
        "--modules", "beetles,aoi",
        "--quality", "lite",
    )
    assert r.returncode == 0, f"CN install failed:\n{r.stdout}"
    # Must preserve user's existing SDK byte-for-byte
    assert sdk_file.read_bytes() == b"USER_CUSTOM_NEWER_SDK", "CN mode overwrote user's 0-mhgu-sdk!"
    # Estrellian & mhol-maps should NOT be installed when only beetles,aoi selected
    assert not (gu_cn / "mods/mhol-estrellian").exists()
    assert not (gu_cn / "mods/mhol-maps").exists()
    assert (gu_cn / "mods/mhol-beetles/romfs/nativeNX/plugins/mhol_beetles.nro").is_file()
    assert (gu_cn / "mods/mhol-aoi-hermitaur/romfs/nativeNX/plugins/mhol_aoi_hermitaur.nro").is_file()
    lo = [l.strip() for l in (gu_cn / "mods/load_order.txt").read_text("utf-8").splitlines() if l.strip() and not l.startswith("#")]
    assert lo == ["0-mhgu-sdk", "1-frontier-weapons", "mhol-core", "mhol-beetles", "mhol-aoi-hermitaur"], lo
    print("PASS [E2E-3] CN Ecosystem (unpacked client + preserves existing SDK + selective modules)")


def main():
    assert EXE.is_file(), f"Missing {EXE}"
    with tempfile.TemporaryDirectory(prefix="mhol_e2e_") as td:
        tmp = Path(td)
        test_reject_invalid_client(tmp)
        test_en_standalone_pak_and_de_coexist(tmp)
        test_cn_ecosystem_unpacked_preserves_sdk(tmp)
    print("PASS ALL MHOL-pansion Installer E2E Tests")


if __name__ == "__main__":
    main()
