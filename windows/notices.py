"""Generate Windows release notices from the actual Cargo and NuGet build inputs."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "macos/release"))
from notices import collect, digest

CACHE = ROOT / "target/notice-cache"
SDK = "https://download.microsoft.com/download/0/F/F/0FF2B061-47DD-4F55-89B6-FD1D8C44F14D/sdk_license.rtf"
DML = "https://api.nuget.org/v3-flatcontainer/microsoft.ai.directml/1.15.4/microsoft.ai.directml.1.15.4.nupkg"


def checked(url, sha):
    dest = CACHE / sha
    if not dest.exists() or digest(dest) != sha:
        subprocess.run(["curl.exe", "-q", "-fsSL", "--retry", "2", "-o", dest, url], check=True)
    if digest(dest) != sha:
        sys.exit(f"Unexpected download for {url}")
    return dest


def rust(messages, output):
    compiled, archives = set(), set()
    with messages.open(encoding="utf-8-sig") as lines:
        for line in lines:
            msg = json.loads(line)
            if msg["reason"] == "compiler-artifact":
                compiled.add(msg["package_id"])
            if msg["reason"] == "build-script-executed" and "static=onnxruntime" in msg["linked_libs"]:
                for link in msg["linked_paths"]:
                    path = Path(link.removeprefix("native=")) / "onnxruntime.lib"
                    if path.is_file():
                        archives.add(digest(path))
    if archives != {"ea936a55f367d8eeaafd50e595a18b254281ed16fe566c614e6e4b10055ce024"}:
        sys.exit("Review the Windows ONNX Runtime static library and its notices.")
    meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1",
                                             "--locked", "--filter-platform", "x86_64-pc-windows-msvc"]))
    text = collect(compiled, {p["id"]: p for p in meta["packages"]}, CACHE, "Windows")
    (output / "Third-Party Notices.txt").write_text(text, encoding="utf-8")
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    shutil.copyfile(sysroot / "share/doc/rust/COPYRIGHT-library.html", output / "Rust Library Notices.html")


def windows(output):
    assets = json.loads((ROOT / "windows/obj/project.assets.json").read_bytes())
    folders = list(map(Path, assets["packageFolders"]))
    deps = {key: pkg["path"] for key, pkg in assets["libraries"].items()
            if not key.startswith("Microsoft.Windows.SDK.BuildTools")}
    for framework in assets["project"]["frameworks"].values():
        for dep in framework["downloadDependencies"]:
            if dep["name"].startswith(("Microsoft.NETCore.App.Runtime.", "Microsoft.WindowsDesktop.App.Runtime.")):
                version = dep["version"][1:].split(",")[0]
                name = dep["name"] + "/" + version
                deps[name] = name.lower()
    terms = []
    licences = {}
    for key, path in sorted(deps.items()):
        pkg = next(base / path for base in folders if (base / path).is_dir())
        files = sorted(f for f in pkg.iterdir() if f.name.lower().startswith(
            ("license", "notice", "thirdpartynotices", "third-party-notices")))
        if not any(f.name.lower().startswith("license") for f in files):
            sys.exit(f"Review missing licence for {key}")
        for f in files:
            text = f.read_text(encoding="utf-8-sig")
            if f.name.lower().startswith("license") and key.startswith("Microsoft."):
                licences.setdefault(text, []).append(key)
            terms.append(f"--- {key} / {f.name} ---\n{text}")
    if not any("Microsoft.NETCore.App.Runtime.win-x64/" in k for k in deps):
        sys.exit("Missing .NET runtime")
    package = checked(DML, "4e7cb7ddce8cf837a7a75dc029209b520ca0101470fcdf275c1f49736a3615b9")
    with zipfile.ZipFile(package) as z:
        if (output.parent / "engine/DirectML.dll").read_bytes() != z.read("bin/x64-win/DirectML.dll"):
            sys.exit("Unexpected DirectML runtime")
        for name in ("LICENSE.txt", "LICENSE-CODE.txt", "ThirdPartyNotices.txt"):
            terms.append(f"--- Microsoft.AI.DirectML 1.15.4 / {name} ---\n" + z.read(name).decode("utf-8-sig"))
        licences[z.read("LICENSE.txt").decode("utf-8-sig")] = ["Microsoft.AI.DirectML 1.15.4"]
    intro = ("Darkroom for Windows\n\nDarkroom is free software under GPLv3. "
             "See LICENSE.txt and SOURCE.txt for your rights and the corresponding source. "
             "The following terms apply only to the separate Microsoft components. "
             "By installing you agree to these terms for those components. "
             "They do not restrict your rights in Darkroom.\n")
    plain = intro + "".join("\n" + ", ".join(names) + "\n" + text for text, names in licences.items())
    escaped = plain.replace("\\", "\\\\").replace("{", "\\{").replace("}", "\\}")
    body = "".join(c if ord(c) < 128 else f"\\u{ord(c)}?" for c in escaped)
    rtf = r"{\rtf1\ansi\uc1{\fonttbl{\f0 Segoe UI;}}\f0\fs18 " + body.replace("\n", "\\par\n") + "}"
    (output / "Terms.rtf").write_text(rtf, encoding="ascii")
    shutil.copyfile(checked(SDK, "dd07eb178e00c6bba4148457fc00ff77cd4887eb521d504186fe59c9ec8bbe62"),
                    output / "Windows SDK.rtf")
    (output / "Windows components.txt").write_text("\n\n".join(terms), encoding="utf-8-sig")


if __name__ == "__main__":
    messages, app = map(Path, sys.argv[1:])
    output = app / "Notices"
    output.mkdir(exist_ok=True)
    CACHE.mkdir(parents=True, exist_ok=True)
    rust(messages, output)
    windows(output)
    for path in sorted(output.iterdir()):
        print(digest(path), path.name)
    for row in Path(__file__).with_suffix(".sha256").read_text().splitlines():
        sha, name = row.split(" ", 1)
        if digest(output / name) != sha:
            sys.exit(f"Review changed notice {name}")
