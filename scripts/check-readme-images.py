#!/usr/bin/env python3
"""Fail if any README references an image that doesn't exist.

- Links to this repository's own files (raw.githubusercontent.com/agentskillspro/serum/main/<path>)
  and relative paths must exist in the checkout and be real, non-empty PNG/WebP/SVG files.
- With --remote, other images (badges) are fetched and must answer 200 without rendering
  a "not found" / "invalid" badge.
"""
import pathlib, re, struct, sys, urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
OWN = "https://raw.githubusercontent.com/agentskillspro/serum/main/"
IMG = re.compile(r'!\[[^\]]*\]\(([^)\s]+)\)|<img[^>]+src="([^"]+)"')
remote = "--remote" in sys.argv
errors, checked = [], 0

def check_local(readme, rel):
    path = (ROOT / rel) if rel.startswith(OWN) or rel.startswith("/") else (readme.parent / rel)
    if rel.startswith(OWN):
        path = ROOT / rel[len(OWN):]
    if not path.is_file():
        return f"{readme.relative_to(ROOT)}: {rel} -> missing {path.relative_to(ROOT) if path.is_relative_to(ROOT) else path}"
    data = path.read_bytes()
    if path.suffix == ".png":
        if data[:8] != b"\x89PNG\r\n\x1a\n":
            return f"{rel}: not a PNG"
        w, h = struct.unpack(">II", data[16:24])
        if w < 100 or h < 50:
            return f"{rel}: suspiciously small ({w}x{h})"
    elif len(data) < 100:
        return f"{rel}: suspiciously small file"
    return None

for readme in sorted(ROOT.rglob("README.md")):
    if any(part in {"target", "node_modules", ".git"} for part in readme.parts):
        continue
    for m in IMG.finditer(readme.read_text(encoding="utf-8")):
        url = m.group(1) or m.group(2)
        checked += 1
        if url.startswith(OWN) or not url.startswith(("http://", "https://")):
            err = check_local(readme, url)
            if err:
                errors.append(err)
        elif remote:
            try:
                req = urllib.request.Request(url, headers={"User-Agent": "serum-readme-check"})
                body = urllib.request.urlopen(req, timeout=20).read().decode("utf-8", "ignore")
                title = re.search(r"<title>([^<]*)</title>", body)
                if title and re.search(r"not found|invalid|inaccessible|error", title.group(1), re.I):
                    errors.append(f"{readme.relative_to(ROOT)}: {url} renders '{title.group(1)}'")
            except Exception as e:  # noqa: BLE001
                errors.append(f"{readme.relative_to(ROOT)}: {url} -> {e}")

if errors:
    print("\n".join(errors))
    sys.exit(1)
print(f"ok: {checked} README image references")
