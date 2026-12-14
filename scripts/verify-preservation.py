"""Check upstream preservation except the exact reviewed RT-off lighting patch."""
from pathlib import Path
import hashlib
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
UPSTREAM = "ede6f8e205eb64d72c0514bd93311b913de28e45"

# Only the reviewed RT-off lighting and reflection-output fixes and tests
# differ from v1.6. Pin their complete LF-normalized contents; every other
# upstream file must still match the original source snapshot.
REVIEWED_PATCHES = {
    "Source/SeriesEmuCore/Graphics/Commands/Draw/HeapBuffers.rs": "fffc0145a03487d009b3e1c663323cc143e41fc554447436896b850dc9822880",
    "Source/SeriesEmuCore/Graphics/Commands/Draw/StateMethods.rs": "5fc41df1865e827a8264535974e8621ba39b3375f53a07d99da0b9ef75a756f4",
    "Source/SeriesEmuCore/Graphics/Pipelines/ReflectFast/FastPassMethods.rs": "336a78d9428a0e1bd9bb5d26e11ae8f3121c2f85607fc6ef11dd39a516ab9328",
    "Source/SeriesEmuCore/Graphics/Pipelines/ReflectFast/SourceTable.rs": "256260fd7749d6e04776885953702a9d8921f0f908f355cb879a30c83824b7c6",
    "Source/SeriesEmuCore/Graphics/Pipelines/ReflectFast/Tests.rs": "f1a98d10ab356634d55a0b896e74198dd45b2edac392df594f2489b3aac28135",
    "Source/SeriesEmuCore/Graphics/Lighting/Ambient/RtShadowHashesTable.rs": "46b643bcb2999ecf42fed98c322632d81dbf8bdb5eb91d7d341394b3f3223cc9",
    "Source/SeriesEmuCore/Graphics/Lighting/Ambient/Tests.rs": "acc92fc970b7aa492d4baa5fc312558619de55a37d53fe5e90ab3dc1bda7bcd4",
}

def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args])

files = git("ls-tree", "-r", "--name-only", UPSTREAM, "Source", "config", "Branding", "build.ps1", "README.md").decode().splitlines()
if not REVIEWED_PATCHES.keys() <= set(files):
    sys.exit("Reviewed patch refers to a file outside the pinned upstream snapshot")
for name in files:
    before = git("show", f"{UPSTREAM}:{name}")
    after = (ROOT / name).read_bytes()
    # Git may check text out as CRLF on Windows. Rust includes source bytes in
    # shader identities, so comparisons otherwise remain byte-for-byte exact.
    before = before.replace(b"\r\n", b"\n")
    after = after.replace(b"\r\n", b"\n")
    expected = REVIEWED_PATCHES.get(name)
    if expected is not None:
        if before == after or hashlib.sha256(after).hexdigest() != expected:
            sys.exit(f"Reviewed lighting patch differs or is missing: {name}")
    elif before != after:
        sys.exit(f"Original file changed: {name}")
assert (ROOT / "crates/victory-formats/src/bcpack-tables.bin").read_bytes() == (ROOT / "Source/SeriesEmuCore/Codecs/BcPackTables.bin").read_bytes()
required = ["Cargo.toml", "Cargo.lock", "apps/victory/Cargo.toml", "apps/victory/src/main.rs", "crates/victory-formats/Cargo.toml"]
assert all((ROOT / p).is_file() for p in required)
print(f"PASS: {len(files) - len(REVIEWED_PATCHES)} original files preserved; {len(REVIEWED_PATCHES)} reviewed lighting files verified; BCPack table identical; XSEmu layout present")
