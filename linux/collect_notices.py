"""Collect verified notices for the two Linux release executables."""
import json
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "macos/release"))
from notices import build_inputs, collect, digest

ORT = "54724f45e1059a017d5725be713aeb70d4a1fcdfdf3b5927fc700dcd6dd9ad2e"


def main():
    output = Path(sys.argv[1])
    packages = {}
    compiled = set()
    for manifest, log in [("Cargo.toml", "engine"), ("linux/Cargo.toml", "desktop")]:
        metadata = json.loads(subprocess.check_output([
            "cargo", "metadata", "--manifest-path", manifest, "--format-version", "1",
            "--locked", "--filter-platform", "x86_64-unknown-linux-gnu",
        ]))
        packages.update({p["id"]: p for p in metadata["packages"]})
        with Path(f"target/linux-{log}.jsonl").open() as messages:
            records = map(json.loads, messages)
            if log == "engine":
                records = list(records)
                for msg in records:
                    if msg["reason"] == "build-script-executed" and "ort-sys" in msg["package_id"]:
                        print("ORT link inputs", msg["linked_libs"], msg["linked_paths"])
                built = build_inputs(records, ORT)
            else:
                built = {m["package_id"] for m in records if m["reason"] == "compiler-artifact"}
        root = metadata["resolve"]["root"]
        if root not in built:
            sys.exit(f"Build log for {manifest} is incomplete")
        compiled.update(built - {root})

    text = collect(compiled, packages, ROOT / "target/notice-cache", "Linux")
    output.mkdir(parents=True, exist_ok=True)
    (output / "Third-Party Notices.txt").write_text(text, encoding="utf-8")
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    shutil.copyfile(sysroot / "share/doc/rust/COPYRIGHT-library.html", output / "Rust Library Notices.html")
    for line in Path("linux/notices.sha256").read_text().splitlines():
        sha, name = line.split("  ", 1)
        actual = digest(output / name)
        print(len(compiled), "dependencies,", actual, name)
        if actual != sha:
            sys.exit(f"Review changed Linux notice {name}")


if __name__ == "__main__":
    main()
