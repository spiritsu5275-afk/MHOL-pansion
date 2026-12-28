"""Package MHOL-pansion 1.0 Zero-Asset One-Click Installer zip + sha256 into D:/MHGU/release/."""
import hashlib
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parent.parent
GU = ROOT.parent
RELEASE = GU / "release"
VERSION = "1.5.1"
TOP = f"MHOL-pansion-{VERSION}-ZeroAsset-Installer"
ZIP_PATH = RELEASE / f"{TOP}.zip"
SHA_PATH = RELEASE / f"{TOP}.zip.sha256"

FORBIDDEN_EXTS = {".arc", ".dds", ".tex", ".mod", ".lmt", ".chr", ".cgf", ".caf", ".fsb", ".wav", ".ogg", ".pak"}


def main():
    RELEASE.mkdir(parents=True, exist_ok=True)
    files = []

    for single in ("mhol-pansion-installer.exe", "LICENSE", "README.md", "README_EN.md", "README_CN.md"):
        p = ROOT / single
        assert p.is_file(), f"Missing {p}"
        files.append((p, f"{TOP}/{single}"))

    reg_file = ROOT / "registry/ids.toml"
    assert reg_file.is_file()
    files.append((reg_file, f"{TOP}/registry/ids.toml"))

    audit_ps1 = ROOT / "tools/audit_ids.ps1"
    if audit_ps1.is_file():
        files.append((audit_ps1, f"{TOP}/tools/audit_ids.ps1"))

    recipes_dir = ROOT / "recipes"
    for p in sorted(recipes_dir.rglob("*")):
        if not p.is_file():
            continue
        ext = p.suffix.lower()
        assert ext not in FORBIDDEN_EXTS, f"Zero-asset policy violation: {p}"
        rel = p.relative_to(ROOT).as_posix()
        files.append((p, f"{TOP}/{rel}"))

    if ZIP_PATH.exists():
        ZIP_PATH.unlink()

    with ZipFile(ZIP_PATH, "w", compression=ZIP_DEFLATED, compresslevel=6) as zf:
        for src, arcname in files:
            zf.write(src, arcname)

    digest = hashlib.sha256(ZIP_PATH.read_bytes()).hexdigest()
    SHA_PATH.write_text(f"{digest}  {ZIP_PATH.name}\n", encoding="utf-8")
    size_mb = ZIP_PATH.stat().st_size / (1024 * 1024)
    print(f"PASS packed {ZIP_PATH.name} ({size_mb:.2f} MB, {len(files)} files, 0 copyrighted assets)")
    print(f"SHA256: {digest}")


if __name__ == "__main__":
    main()
