#!/usr/bin/env python3
"""Build the `serum-cli` PyPI wheels from the release archives.

    python3 scripts/packaging/wheels.py <version> <dist-dir> <out-dir>

<dist-dir> holds the release archives (serum-linux-x86_64.tar.gz, ...). Nothing
is compiled: each wheel carries the exact binary attached to the GitHub Release,
installed as a script, so `pipx install serum-cli` and `uvx --from serum-cli
serum` run the native CLI. Fails if any platform archive is missing.
"""
import base64
import hashlib
import io
import re
import stat
import sys
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NAME = "serum-cli"
DIST = "serum_cli"
REPO = "https://github.com/agentskillspro/serum"

# release archive -> (binary inside it, wheel platform tag)
PLATFORMS = {
    # The Linux binaries are static musl builds, so one wheel serves glibc and
    # musl distributions alike.
    "linux-x86_64": ("serum", "manylinux_2_17_x86_64.manylinux2014_x86_64.musllinux_1_1_x86_64"),
    "linux-arm64": ("serum", "manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64"),
    "darwin-x86_64": ("serum", "macosx_10_12_x86_64"),
    "darwin-arm64": ("serum", "macosx_11_0_arm64"),
    "windows-x86_64": ("serum.exe", "win_amd64"),
}


def pep440(version: str) -> str:
    """Cargo's `0.1.0-rc.1` is PEP 440's `0.1.0rc1`."""
    m = re.fullmatch(r"(\d+\.\d+\.\d+)(?:-(alpha|beta|rc)\.?(\d+))?", version)
    if not m:
        sys.exit(f"cannot express version {version!r} in PEP 440")
    base, pre, n = m.groups()
    return base + ({"alpha": "a", "beta": "b", "rc": "rc"}[pre] + n if pre else "")


def cargo_description() -> str:
    toml = (ROOT / "crates/serum-cli/Cargo.toml").read_text()
    return re.search(r'^description = "(.*)"$', toml, re.M).group(1)


def long_description(tag: str) -> str:
    """The README, with repo-relative links made absolute (PyPI cannot resolve them)."""
    readme = (ROOT / "README.md").read_text()

    def absolute(m: re.Match) -> str:
        target = m.group(2)
        if re.match(r"[a-z]+:|#|/", target):
            return m.group(0)
        return f"{m.group(1)}({REPO}/blob/{tag}/{target})"

    return re.sub(r"(\]\s?)\(([^)\s]+)\)", absolute, readme)


def metadata(version: str, tag: str) -> str:
    fields = [
        ("Metadata-Version", "2.1"),
        ("Name", NAME),
        ("Version", version),
        ("Summary", cargo_description()),
        ("Home-page", "https://serum.agentskillspro.com"),
        ("Author", "AgentSkillsPro"),
        ("Author-email", "contact@agentskillspro.com"),
        ("License", "MIT"),
        ("Project-URL", "Documentation, https://serum.agentskillspro.com/docs/"),
        ("Project-URL", f"Source, {REPO}"),
        ("Project-URL", f"Changelog, {REPO}/blob/main/CHANGELOG.md"),
        ("Keywords", "llm,evaluation,testing,benchmark,agents,cli"),
        ("Classifier", "Environment :: Console"),
        ("Classifier", "Intended Audience :: Developers"),
        ("Classifier", "License :: OSI Approved :: MIT License"),
        ("Classifier", "Programming Language :: Rust"),
        ("Classifier", "Topic :: Software Development :: Testing"),
        ("Classifier", "Topic :: Scientific/Engineering :: Artificial Intelligence"),
        ("Requires-Python", ">=3.8"),
        ("Description-Content-Type", "text/markdown"),
    ]
    head = "".join(f"{k}: {v}\n" for k, v in fields)
    return head + "\n" + long_description(tag)


def read_binary(archive: Path, binary: str) -> bytes:
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as z:
            return z.read(binary)
    with tarfile.open(archive) as t:
        f = t.extractfile(binary)
        if f is None:
            sys.exit(f"{archive.name} has no {binary}")
        return f.read()


def record_line(path: str, data: bytes) -> str:
    digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    return f"{path},sha256={digest},{len(data)}"


def build(version: str, tag: str, platform: str, binary: bytes, exe: str, plat_tag: str, out: Path) -> Path:
    dist_info = f"{DIST}-{version}.dist-info"
    files = [
        (f"{DIST}-{version}.data/scripts/{exe}", binary, True),
        (f"{dist_info}/METADATA", metadata(version, tag).encode(), False),
        (f"{dist_info}/LICENSE", (ROOT / "LICENSE").read_bytes(), False),
        (
            f"{dist_info}/WHEEL",
            (
                "Wheel-Version: 1.0\nGenerator: serum scripts/packaging/wheels.py\nRoot-Is-Purelib: false\n"
                + "".join(f"Tag: py3-none-{t}\n" for t in plat_tag.split("."))
            ).encode(),
            False,
        ),
    ]
    record = "\n".join(record_line(p, d) for p, d, _ in files) + f"\n{dist_info}/RECORD,,\n"
    files.append((f"{dist_info}/RECORD", record.encode(), False))

    wheel = out / f"{DIST}-{version}-py3-none-{plat_tag}.whl"
    with zipfile.ZipFile(wheel, "w", zipfile.ZIP_DEFLATED) as z:
        for path, data, executable in files:
            info = zipfile.ZipInfo(path, date_time=(2020, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = (stat.S_IFREG | (0o755 if executable else 0o644)) << 16
            z.writestr(info, data)
    return wheel


def main() -> None:
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    cargo_version, dist_dir, out_dir = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
    version, tag = pep440(cargo_version), f"v{cargo_version}"
    out_dir.mkdir(parents=True, exist_ok=True)
    for platform, (exe, plat_tag) in PLATFORMS.items():
        matches = [p for p in dist_dir.glob(f"serum-{platform}.*") if p.name.endswith((".tar.gz", ".zip"))]
        if len(matches) != 1:
            sys.exit(f"expected one archive for {platform} in {dist_dir}, found {len(matches)}")
        wheel = build(version, tag, platform, read_binary(matches[0], exe), exe, plat_tag, out_dir)
        print(wheel.name)


if __name__ == "__main__":
    main()
