"""Unpacking the zips that `darkroom setup` (GraXpert for Linux) and `darkroom get-starnet`
download, without letting an entry land outside the target folder.

A lexical check of each name is not enough: a zip can hold a symlink ``a -> ..`` and then an
entry ``a/x`` that is written through it. So:

- names must be relative, without a ``..`` component (``..foo`` is a fine name);
- directories and regular files are written first, and before each write every folder on the
  way is checked to be a real folder (not a symlink) inside the real target root; files are
  opened with O_NOFOLLOW | O_EXCL, so an existing link or file is never written through;
- symlinks are created last, and only when their target is relative and stays inside the
  tree, both as written and once resolved against the finished tree (so chained links
  cannot point out of it either).

Any violation raises StageError; the caller unpacks into a fresh temporary folder and deletes
it on failure.
"""
from __future__ import annotations

import os
import re
import stat
import zipfile
import zlib
from pathlib import Path

from . import tools

CHUNK = 1 << 20
MAX_EXTRACT_BYTES = 4 << 30         # 4 GiB total decompressed cap across a single archive
MACOS_JUNK = "__MACOSX/"


def _parts(name: str) -> list[str]:
    return [p for p in re.split(r"[\\/]+", name) if p not in ("", ".")]


def safe_name(name: str) -> bool:
    """A relative entry name without '..' components, drive letters or NUL bytes."""
    if not name or "\0" in name or name.startswith(("/", "\\")):
        return False
    parts = _parts(name)
    return bool(parts) and ".." not in parts and ":" not in parts[0]


def _inside(root: str, p: str) -> bool:
    return p == root or os.path.commonpath([root, p]) == root


def members(z: zipfile.ZipFile) -> list[zipfile.ZipInfo]:
    return [i for i in z.infolist() if not i.filename.startswith(MACOS_JUNK)]


def is_symlink(i: zipfile.ZipInfo) -> bool:
    return stat.S_ISLNK(i.external_attr >> 16)


def _real_dir(root: str, rel: list[str], create: bool, what: str, zname: str) -> str:
    """The folder root/rel[0]/rel[1]/..., each component a real folder inside root (created when
    missing and create is set); never follows a symlink."""
    cur = root
    for part in rel:
        cur = os.path.join(cur, part)
        try:
            st = os.lstat(cur)
        except FileNotFoundError:
            if not create:
                raise tools.StageError(f"{zname}: {what}: folder {part!r} is missing") from None
            os.mkdir(cur, 0o755)
            continue
        if stat.S_ISLNK(st.st_mode):
            raise tools.StageError(f"{zname} writes {what} through a symlink ({part!r}); refused")
        if not stat.S_ISDIR(st.st_mode):
            raise tools.StageError(f"{zname}: {what}: {part!r} is not a folder")
    real = os.path.realpath(cur)
    if not _inside(root, real):
        raise tools.StageError(f"{zname}: {what} would be written outside the target folder; refused")
    return cur


def extract(zip_path: Path, into: Path, z: zipfile.ZipFile | None = None) -> None:
    """Unpack zip_path into the folder ``into`` (created if missing), keeping executable bits and
    in-tree symlinks; refuse anything that would write or point outside it."""
    if z is None:
        try:
            z = zipfile.ZipFile(zip_path)
        except (zipfile.BadZipFile, OSError) as e:
            raise tools.StageError(f"{zip_path.name} is not a readable zip: {e}") from None
        with z:
            return extract(zip_path, into, z)
    zname = zip_path.name
    infos = members(z)
    for i in infos:
        if not safe_name(i.filename):
            raise tools.StageError(f"{zname} contains an unsafe path: {i.filename!r}")
    into.mkdir(parents=True, exist_ok=True)
    root = os.path.realpath(into)
    links = []
    total_written = 0
    for i in infos:                                     # 1. folders and regular files
        parts = _parts(i.filename)
        if is_symlink(i):
            links.append((i, parts))
            continue
        if i.is_dir() or i.filename.endswith("\\") or stat.S_ISDIR(i.external_attr >> 16):
            _real_dir(root, parts, True, i.filename, zname)
            continue
        parent = _real_dir(root, parts[:-1], True, i.filename, zname)
        target = os.path.join(parent, parts[-1])
        mode = i.external_attr >> 16
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0)
        try:
            fd = os.open(target, flags, 0o600)
        except FileExistsError:
            raise tools.StageError(f"{zname} has {i.filename!r} twice; refused") from None
        try:
            with os.fdopen(fd, "wb") as dst, z.open(i) as src:
                while True:
                    chunk = src.read(CHUNK)
                    if not chunk:
                        break
                    total_written += len(chunk)
                    if total_written > MAX_EXTRACT_BYTES:
                        raise tools.StageError(f"{zname} exceeds the {MAX_EXTRACT_BYTES:,}-byte extraction limit; refused")
                    dst.write(chunk)
                os.fchmod(dst.fileno(), 0o755 if mode & 0o111 else 0o644)
        except tools.StageError:
            raise                                       # the size limit: already says what happened
        except (zipfile.BadZipFile, zlib.error, EOFError, RuntimeError) as e:
            raise tools.StageError(f"{zname} is corrupt while unpacking {i.filename}: {e}") from None
        except OSError as e:                            # a full disk or permissions, not a bad archive
            raise tools.StageError(f"could not write {i.filename} from {zname}: {e}") from None
    made = []
    for i, parts in links:                              # 2. symlinks, after every file
        try:
            with z.open(i) as src:
                raw_link = src.read(4097)
        except (zipfile.BadZipFile, zlib.error, EOFError, RuntimeError, OSError) as e:
            raise tools.StageError(f"{zname} is corrupt while reading symlink {i.filename}: {e}") from None
        if len(raw_link) > 4096:
            raise tools.StageError(f"{zname} has an oversized symlink target: {i.filename}")
        try:
            link = raw_link.decode("utf-8", errors="strict")
        except UnicodeDecodeError:
            raise tools.StageError(f"{zname} has a non-UTF-8 symlink target: {i.filename}") from None
        if not link or "\0" in link or link.startswith(("/", "\\")) or re.match(r"^[A-Za-z]:", link):
            raise tools.StageError(f"{zname} has a symlink with an absolute or invalid target: {i.filename}")
        parent = _real_dir(root, parts[:-1], True, i.filename, zname)
        lexical = os.path.normpath(os.path.join(parent, link))
        if not _inside(root, lexical) or not _inside(root, os.path.realpath(lexical)):
            raise tools.StageError(f"{zname} has a symlink pointing outside it: {i.filename}")
        target = os.path.join(parent, parts[-1])
        try:
            os.symlink(link, target)
        except FileExistsError:
            raise tools.StageError(f"{zname} has {i.filename!r} twice; refused") from None
        made.append((i.filename, target))
    for name, target in made:                           # 3. chains of links must stay inside too
        if not _inside(root, os.path.realpath(target)):
            raise tools.StageError(f"{zname} has a symlink pointing outside it: {name}")


def read_member(z: zipfile.ZipFile, name: str, limit: int) -> bytes:
    """The bytes of one regular-file member, at most limit bytes."""
    i = z.getinfo(name)
    if is_symlink(i) or i.is_dir():
        raise tools.StageError(f"{name} in the zip is not a regular file")
    if i.file_size > limit:
        raise tools.StageError(f"{name} in the zip is {i.file_size:,} bytes; more than the {limit:,} expected")
    try:
        with z.open(i) as f:
            data = f.read(limit + 1)
    except (zipfile.BadZipFile, zlib.error, EOFError, RuntimeError, OSError) as e:
        raise tools.StageError(f"cannot read {name} from the zip: {e}") from None
    if len(data) > limit:
        raise tools.StageError(f"{name} in the zip is larger than the {limit:,} bytes expected")
    return data
