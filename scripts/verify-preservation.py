"""Check that SeriesEMUXS leaves the entire original implementation intact."""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
UPSTREAM = "ede6f8e205eb64d72c0514bd93311b913de28e45"

def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args])

files = git("ls-tree", "-r", "--name-only", UPSTREAM, "Source", "config", "Branding", "build.ps1", "README.md").decode().splitlines()
for name in files:
    before = git("show", f"{UPSTREAM}:{name}")
    after = (ROOT / name).read_bytes()
    # Git may check text out as CRLF on Windows. Rust includes source bytes in
    # shader identities, so comparisons otherwise remain byte-for-byte exact.
    if before != after and before.replace(b"\r\n", b"\n") != after.replace(b"\r\n", b"\n"):
        sys.exit(f"Original file changed: {name}")
assert (ROOT / "crates/victory-formats/src/bcpack-tables.bin").read_bytes() == (ROOT / "Source/SeriesEmuCore/Codecs/BcPackTables.bin").read_bytes()
required = ["Cargo.toml", "Cargo.lock", "apps/victory/Cargo.toml", "apps/victory/src/main.rs", "crates/victory-formats/Cargo.toml"]
assert all((ROOT / p).is_file() for p in required)
print(f"PASS: {len(files)} original files preserved; BCPack table identical; XSEmu layout present")
