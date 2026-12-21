"""Collect notices for the actual Mac build, including build tools and macros.

Run from the repository root after Cargo writes its JSON build messages.
The package script checks both outputs against the reviewed digests.
"""

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


HERE = Path(__file__).resolve().parent
RUNTIME = "ONNX-Runtime-1.22.0"
RUNTIME_SHA256 = "e5c83560aa9e88afa39d9dca9fb5f5a767e28adb5458d1c36fe0357131b6af8b"
PREFIXES = ("license", "licence", "copyright", "copying", "notice", "third_party", "unlicense")


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            sha.update(block)
    return sha.hexdigest()


def fetch(url, expected, cache):
    path = cache / expected
    if not path.is_file() or digest(path) != expected:
        cache.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as tmp:
            partial = Path(tmp.name)
        try:
            subprocess.run(["curl", "-q", "--proto", "=https", "-fsSL", "--retry", "2",
                            "--max-time", "45", "-o", partial, url], check=True)
            if digest(partial) != expected:
                sys.exit(f"Notice checksum mismatch for {url}")
            partial.replace(path)
        finally:
            partial.unlink(missing_ok=True)
    return path.read_text(encoding="utf-8")


def build_inputs(messages, runtime_sha256=None):
    # Count each compiled package once, even if Cargo reused a cached artifact.
    compiled = set()
    archives = set()
    for msg in messages:
        if msg["reason"] == "compiler-artifact":
            compiled.add(msg["package_id"])
        if msg["reason"] == "build-script-executed" and "static=onnxruntime" in msg["linked_libs"]:
            for link in msg["linked_paths"]:
                archive = Path(link.removeprefix("native=")) / "libonnxruntime.a"
                if archive.is_file():
                    archives.add(archive)
    if len(archives) != 1 or digest(archives.pop()) != (runtime_sha256 or RUNTIME_SHA256):
        sys.exit("Unexpected ONNX Runtime archive. Review the runtime version and notices.")
    return compiled


def crate_texts(root):
    # Include nested notices for vendored code such as ring's fiat implementation.
    for path in sorted(root.rglob("*")):
        if path.relative_to(root).parts[0] == "tests":
            continue
        if path.name.lower().startswith(PREFIXES) and path.is_file():
            yield str(path.relative_to(root)), path.read_text(encoding="utf-8")


def collect(compiled, packages, cache, platform="Mac"):
    extra = {}
    for line in (HERE / "notice-sources.txt").read_text().splitlines():
        if line and not line.startswith("#"):
            name, expected, url = line.split()
            extra.setdefault(name, []).append((url, expected))
    if platform in ("Windows", "Linux"):
        # These registry archives omit licence files. Use their declared
        # Apache-2.0 option (including dual-licensed packages).
        for name in ("gl_generator-0.14.0", "khronos_api-3.1.0", "gpu-alloc-0.6.2",
                     "gpu-alloc-types-0.3.1", "gpu-descriptor-0.3.2", "gpu-descriptor-types-0.2.0",
                     "spirv-0.3.0+sdk-1.3.268.0"):
            if platform == "Linux" and name in {"gl_generator-0.14.0", "khronos_api-3.1.0"}:
                continue
            extra[name] = [("https://www.apache.org/licenses/LICENSE-2.0.txt",
                            "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30")]
        for mac_only in ("block-0.1.6", "malloc_buf-0.0.6"):
            extra.pop(mac_only)
    result = []
    names = set()
    for key in sorted(compiled):
        pkg = packages[key]
        if pkg["name"] == "darkroom" and pkg["source"] is None:
            continue
        name = pkg["name"] + "-" + pkg["version"]
        if not pkg["source"] or not pkg["source"].startswith("registry+") or name in names:
            sys.exit(f"Review non-registry or ambiguous package {name}")
        names.add(name)
        root = Path(pkg["manifest_path"]).parent
        texts = list(crate_texts(root))
        for url, expected in extra.pop(name, []):
            text = fetch(url, expected, cache)
            if name == "block-0.1.6":
                # This crate has no separate text or copyright year. Identify
                # its declared author without inventing a date or a rights holder.
                text = text.replace("Copyright (c) <year> <copyright holders>",
                                    "Package author: " + ", ".join(pkg["authors"]))
            texts.append((url, text))
        if not texts or any(not text.strip() for _, text in texts):
            sys.exit(f"Missing licence text for {name}")
        result.append(f"\n=== {name} ({pkg['license']}) ===\n"
                      f"https://crates.io/crates/{pkg['name']}/{pkg['version']}\n")
        result.extend(f"\n--- {label} ---\n{text}\n" for label, text in texts)
    runtime = extra.pop(RUNTIME)
    if not names or extra:
        sys.exit(f"Review the build and unmatched notice sources {sorted(extra)}")
    header = (f"Darkroom for {platform} — third-party notices\n\n"
              f"{RUNTIME}\n"
              f"{len(names)} Rust packages compiled for this build, including build tools and macros.\n"
              "See Rust Library Notices.html for the standard library.\n")
    return header + "".join(f"\n--- {url} ---\n{fetch(url, sha, cache)}\n"
                            for url, sha in runtime) + "".join(result)


def main():
    messages, output = map(Path, sys.argv[1:])
    with messages.open(encoding="utf-8") as f:
        compiled = build_inputs(map(json.loads, f))
    meta = json.loads(subprocess.check_output([
        "cargo", "metadata", "--format-version", "1", "--locked",
        "--filter-platform", "aarch64-apple-darwin",
    ]))
    packages = {p["id"]: p for p in meta["packages"]}
    text = collect(compiled, packages, Path("target/notice-cache"))
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    output.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(sysroot / "share/doc/rust/COPYRIGHT-library.html", output / "Rust Library Notices.html")
    (output / "Third-Party Notices.txt").write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
