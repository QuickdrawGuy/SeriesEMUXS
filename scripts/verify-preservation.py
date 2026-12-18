"""Require every pinned SnakeEmus engine file unchanged; no engine exceptions."""
from pathlib import Path
import json
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
PIN = json.loads((ROOT / "SNAKE_ENGINE.json").read_text())
UPSTREAM = PIN["commit"]


def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args])


original = {}
for entry in git("ls-tree", "-rz", UPSTREAM).split(b"\0"):
    if not entry:
        continue
    meta, name = entry.split(b"\t", 1)
    mode, kind, sha = meta.split()
    if kind != b"blob":
        sys.exit("Unexpected upstream tree entry")
    if not name.startswith(b".github/"):
        original[name.decode()] = (mode, sha)

roots = sorted({name.split("/")[0] for name in original})
indexed = {}
for entry in git("ls-files", "--stage", "-z", "--", *roots).split(b"\0"):
    if not entry:
        continue
    meta, name = entry.split(b"\t", 1)
    mode, sha, stage = meta.split()
    if stage != b"0":
        sys.exit(f"Unresolved SnakeEmus file: {name.decode()}")
    indexed[name.decode()] = (mode, sha)
if indexed != original:
    changed = sorted(name for name in original.keys() | indexed.keys()
                     if original.get(name) != indexed.get(name))
    sys.exit(f"Pinned SnakeEmus files differ in Git: {changed}")

present = set(git("ls-files", "--cached", "--others", "--exclude-standard",
                  "-z", "--", *roots).decode().strip("\0").split("\0"))
if present != set(original):
    sys.exit(f"Unexpected or missing SnakeEmus files: {sorted(present ^ set(original))}")

# Read all expected blobs in one process, and check the files actually built.
# Git may use CRLF for text checkouts on Windows. Binary data remains exact.
objects = subprocess.check_output(
    ["git", "-C", str(ROOT), "cat-file", "--batch"],
    input=b"\n".join(sha for _, sha in original.values()) + b"\n",
)
offset = 0
for name, (mode, sha) in original.items():
    end = objects.index(b"\n", offset)
    actual_sha, kind, size = objects[offset:end].split()
    if actual_sha != sha or kind != b"blob":
        sys.exit(f"Cannot read pinned SnakeEmus file: {name}")
    offset = end + 1
    before = objects[offset:offset + int(size)]
    offset += int(size) + 1
    path = ROOT / name
    if mode != b"100644" or not path.is_file():
        sys.exit(f"Unexpected or missing SnakeEmus file: {name}")
    after = path.read_bytes()
    if b"\0" not in before[:8000]:
        before = before.replace(b"\r\n", b"\n")
        after = after.replace(b"\r\n", b"\n")
    if before != after:
        sys.exit(f"Pinned SnakeEmus working file changed: {name}")

assert (ROOT / "crates/victory-formats/src/bcpack-tables.bin").read_bytes() == (
    ROOT / "Source/SeriesEmuCore/Codecs/BcPackTables.bin").read_bytes()
required = ["Cargo.toml", "Cargo.lock", "apps/victory/Cargo.toml",
            "apps/victory/src/main.rs", "crates/victory-formats/Cargo.toml"]
assert all((ROOT / name).is_file() for name in required)
print(f"PASS: all {len(original)} pinned SnakeEmus files preserved; "
      "zero adapter changes inside the engine; BCPack identical; XSEmu layout present")
