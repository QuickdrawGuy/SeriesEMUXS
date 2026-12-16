"""Check upstream preservation except exact reviewed lighting, shader-export and diagnostics patches."""
from pathlib import Path
import hashlib
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
UPSTREAM = "ede6f8e205eb64d72c0514bd93311b913de28e45"

# Only the reviewed RT-off lighting, reflection-output, shader-export, diagnostics and tests
# differ from v1.6. Pin their complete LF-normalized contents; every other
# upstream file must still match the original source snapshot.
REVIEWED_PATCHES = {
    "Source/SeriesEmu/Main.rs": "a8ead3b0b81f785593f1b51e4c441abc1e29187a0f7b255fa7287e4acf34991e",
    "Source/SeriesEmuCore/System/Logging.rs": "cb7fa0209a136840561ac84de662429873aafd373d2bb6e1255aa10f0d840f32",
    "Source/SeriesEmuCore/Graphics/Host/MeterMethods.rs": "6d517224ef9844b3753639cc686c65032203522b3ec321896225d217812e0a29",
    "Source/SeriesEmuCore/Graphics/MemoryManagement/CardZones/StampsOps.rs": "f497663de4849dbb2e123dfaf320db3350fe14546c578857ef7f956b5da9450b",
    "Source/SeriesEmuCore/Graphics/Commands/Draw/HeapBuffers.rs": "fffc0145a03487d009b3e1c663323cc143e41fc554447436896b850dc9822880",
    "Source/SeriesEmuCore/Graphics/Commands/Draw/StateMethods.rs": "5fc41df1865e827a8264535974e8621ba39b3375f53a07d99da0b9ef75a756f4",
    "Source/SeriesEmuCore/Graphics/Pipelines/ReflectFast/FastPassMethods.rs": "336a78d9428a0e1bd9bb5d26e11ae8f3121c2f85607fc6ef11dd39a516ab9328",
    "Source/SeriesEmuCore/Graphics/Pipelines/ReflectFast/SourceTable.rs": "256260fd7749d6e04776885953702a9d8921f0f908f355cb879a30c83824b7c6",
    "Source/SeriesEmuCore/Graphics/Pipelines/ReflectFast/Tests.rs": "f1a98d10ab356634d55a0b896e74198dd45b2edac392df594f2489b3aac28135",
    "Source/SeriesEmuCore/Graphics/Lighting/Ambient/RtShadowHashesTable.rs": "46b643bcb2999ecf42fed98c322632d81dbf8bdb5eb91d7d341394b3f3223cc9",
    "Source/SeriesEmuCore/Graphics/Lighting/Ambient/Tests.rs": "acc92fc970b7aa492d4baa5fc312558619de55a37d53fe5e90ab3dc1bda7bcd4",
    "Source/SeriesEmuCore/ShaderIr/Emit/Bitcode/TyOps.rs": "ec7b726f3707728642ae8e92832cfe43d06994932c25824e2927f021020da8c3",
    "Source/SeriesEmuCore/ShaderIr/Emit/Lower/LowerDefs.rs": "1b12af7eddb944ad39c634ad0acf34120f420f8a5295faa2ce6481ddbbca0036",
    "Source/SeriesEmuCore/ShaderIr/Emit/Lower/DefBlockOf.rs": "bb7b44ab53d259f1b124428b0c08f0f2f0698fa9d800cfe87113b18482dcc43a",
    "Source/SeriesEmuCore/ShaderIr/Emit/Lower/ReadersMethods.rs": "e8f946fe44080c90b7957be2b87199c64e9b5f93bed9da3fd2486baa4eb6f8b6",
    "Source/SeriesEmuCore/ShaderIr/Emit/Lower/RunOps.rs": "ae4a95d8c05ef6279bcca10f727d412140ea84220fb6cc6b71b73800ea1684e5",
    "Source/SeriesEmuCore/ShaderIr/Emit/Lower/ScrubColorExport.rs": "2fe00da5b96bc04ffcf295b2dec8b18abe8916b232ddae22a0b8caf780e0bcd4",
    "Source/SeriesEmuCore/ShaderIr/Emit/StructuralTests.rs": "f5aae447f419b620cad90160b8a1e0c7d1d198b656a7e6f6dcd74f5c945a0fa5",
}

REVIEWED_ADDITIONS = {
    "Source/SeriesEmuCore/System/Logging/SessionLog.rs": "a01a22758dc1739a62adecce1bfa6cfc130dfdd667a8212de05b06399bccf447",
    "Source/SeriesEmuCore/ShaderIr/Emit/StructuralTests/PixelExportJoin.rs": "fd2f2deb00dd0940d82f6d1a0ba8e67fa2d247c7d5988f057de249905af4ea17",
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
            sys.exit(f"Reviewed source patch differs or is missing: {name}")
    elif before != after:
        sys.exit(f"Original file changed: {name}")
for name, expected in REVIEWED_ADDITIONS.items():
    after = (ROOT / name).read_bytes().replace(b"\r\n", b"\n")
    if hashlib.sha256(after).hexdigest() != expected:
        sys.exit(f"Reviewed added source differs: {name}")
present = set(git("ls-files", "--cached", "--others", "--exclude-standard", "Source", "config", "Branding", "build.ps1", "README.md").decode().splitlines())
if present != set(files) | REVIEWED_ADDITIONS.keys():
    sys.exit(f"Unexpected or missing original/source files: {sorted(present ^ (set(files) | REVIEWED_ADDITIONS.keys()))}")
assert (ROOT / "crates/victory-formats/src/bcpack-tables.bin").read_bytes() == (ROOT / "Source/SeriesEmuCore/Codecs/BcPackTables.bin").read_bytes()
required = ["Cargo.toml", "Cargo.lock", "apps/victory/Cargo.toml", "apps/victory/src/main.rs", "crates/victory-formats/Cargo.toml"]
assert all((ROOT / p).is_file() for p in required)
print(f"PASS: {len(files) - len(REVIEWED_PATCHES)} original files preserved; {len(REVIEWED_PATCHES)} reviewed modified and {len(REVIEWED_ADDITIONS)} added source files verified; BCPack table identical; XSEmu layout present")
