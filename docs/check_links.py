"""Check local inline links, images and heading fragments in tracked Markdown."""

from pathlib import Path
import re
import subprocess
from urllib.parse import unquote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(r'(?:\]\(|(?:href|src)=")([^"\s)]+)')
FENCE = re.compile(r"^`{3}.*?^`{3}.*?$", re.M | re.S)


def anchors(text):
    ids = set(re.findall(r'(?:id|name)="([^"]+)"', text))
    for title in re.findall(r"^#+ +(.+)$", text, re.M):
        title = re.sub(r"\[(.*?)\]\(.*?\)", r"\1", title)
        base = re.sub(r"[^\w -]", "", title.lower().strip()).replace(" ", "-")
        slug = base
        suffix = 0
        while slug in ids:
            suffix += 1
            slug = f"{base}-{suffix}"
        ids.add(slug)
    return ids


def main():
    tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode().split("\0")
    files = {ROOT / f for f in tracked if f}
    directories = {p for f in files for p in f.parents if p.is_relative_to(ROOT)}
    pages = {p: FENCE.sub("", p.read_text(encoding="utf-8")) for p in files if p.suffix == ".md"}
    headings = {p: anchors(text) for p, text in pages.items()}
    errors = []
    count = 0
    for page, text in pages.items():
        for ref in LINK.findall(text):
            url = urlsplit(ref)
            if url.scheme or url.netloc:
                continue
            count += 1
            dest = (page.parent / unquote(url.path)).resolve() if url.path else page
            if dest in directories and dest / "README.md" in pages:
                dest /= "README.md"
            if dest not in files and dest not in directories:
                errors.append(f"{page.relative_to(ROOT)} missing target {ref}")
            elif dest in pages and url.fragment and unquote(url.fragment) not in headings[dest]:
                errors.append(f"{page.relative_to(ROOT)} missing heading {ref}")
    if errors:
        raise SystemExit("\n".join(sorted(errors)))
    print(f"Checked {count} local references in {len(pages)} Markdown files.")


if __name__ == "__main__":
    main()
