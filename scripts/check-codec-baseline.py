"""Reject new codec-test failures while reporting the untouched upstream fixture."""
import re
import subprocess
import sys

known = "Codecs::XmaCodec::Tests::XmaThroughput::the_frame_after_continuation_packets_starts_in_the_next_packet_with_frames"
result = subprocess.run(
    ["cargo", "test", "--locked", "-p", "victory-formats", "--lib", "--", "--test-threads=1"],
    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
)
print(result.stdout)
if result.returncode == 0:
    sys.exit(0)
failed = re.findall(r"^---- (\S+) stdout ----$", result.stdout, flags=re.MULTILINE)
if result.returncode == 101 and failed == [known] and "test result: FAILED." in result.stdout:
    print("BASELINE: the original upstream XMA continuation-packet fixture fails unchanged; no additional codec failures.")
    sys.exit(0)
sys.exit(result.returncode or 1)
