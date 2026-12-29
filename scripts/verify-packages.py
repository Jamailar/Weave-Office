#!/usr/bin/env python3
"""Check the release manifest, downloaded packages and optional GitHub release JSON.

Python 3.11+, standard library only. This command reads local files and never
downloads, runs, uploads or publishes anything. See packaging/README.md.
"""

import argparse
import hashlib
import json
from pathlib import Path
import re


MANIFEST = "SHA256SUMS.txt"
SUFFIXES = (
    "linux-x64.tar.gz", "linux-arm64.tar.gz",
    "macos-arm64.dmg", "macos-x64.dmg",
    "windows-x64-setup.exe", "windows-x86-setup.exe", "windows-arm64-setup.exe",
    "windows-x64.zip",
)


def checksum(path):
    if path.is_symlink() or not path.is_file() or not path.stat().st_size:
        raise ValueError(f"missing, linked or empty file: {path.name}")
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read_manifest(path, expected):
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 8192:
        raise ValueError(f"missing or invalid {MANIFEST}")
    hashes = {}
    for line in path.read_bytes().decode("ascii").splitlines():
        match = re.fullmatch(r"([0-9a-f]{64}) [ *](.+)", line)
        if not match or match[2] not in expected or match[2] in hashes:
            raise ValueError(f"unexpected or duplicate line in {MANIFEST}: {line[:120]!r}")
        hashes[match[2]] = match[1]
    if missing := expected - hashes.keys():
        raise ValueError(f"incomplete {MANIFEST}: {sorted(missing)}")
    return hashes


def check_release(release, version, hashes, commit, draft, published):
    if release["tag_name"] != f"v{version}":
        raise ValueError("GitHub release tag does not match the requested version")
    if commit is not None and (not re.fullmatch("[0-9a-f]{40}", commit)
                               or release["target_commitish"] != commit):
        raise ValueError("GitHub release target must match the full build commit")
    if draft:
        notes = (release.get("body") or "").strip()
        if release["draft"] is not True or not notes or notes.startswith("@"):
            raise ValueError("expected an unpublished draft with release notes")
    if published and (release.get("draft") is not False or release.get("prerelease") is not False
                      or not isinstance(release.get("published_at"), str)
                      or not release["published_at"].strip()):
        raise ValueError("expected a published, stable release")
    assets = release["assets"]
    if len(assets) != len(hashes) or {a["name"] for a in assets} != hashes.keys():
        raise ValueError("expected exactly the eight packages and their manifest on GitHub")
    for asset in assets:
        name = asset["name"]
        if (asset["state"] != "uploaded" or type(asset["size"]) is not int or asset["size"] <= 0
                or asset["digest"] != f"sha256:{hashes[name]}"):
            raise ValueError(f"incomplete upload or GitHub digest mismatch: {name}")
    return {a["name"]: a["size"] for a in assets}


def verify(folder, version, *, metadata=None, commit=None, draft=False, require_all=False,
           published=False):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("expected a version such as 0.1.7")
    if (commit is not None or draft or published) and not metadata:
        raise ValueError("--commit, --draft and --published require --metadata")
    if draft and published:
        raise ValueError("--draft and --published are mutually exclusive")
    if draft and not commit:
        raise ValueError("--draft requires the full --commit")
    # Never construct a local path from an unchecked manifest entry.
    expected = {f"WeaveOffice-{version}-{suffix}" for suffix in SUFFIXES}
    manifest = folder / MANIFEST
    hashes = read_manifest(manifest, expected)
    sizes = {}
    if metadata:
        release = json.loads(metadata.read_bytes())
        sizes = check_release(release, version, {**hashes, MANIFEST: checksum(manifest)},
                              commit, draft, published)
        if sizes[MANIFEST] != manifest.stat().st_size:
            raise ValueError(f"GitHub size mismatch: {MANIFEST}")
    present = expected.intersection(item.name for item in folder.iterdir())
    if not present:
        raise ValueError("download at least one package alongside the manifest")
    if require_all and present != expected:
        raise ValueError(f"missing local packages: {sorted(expected - present)}")
    for name in sorted(present):
        if sizes and sizes[name] != (folder / name).lstat().st_size:
            raise ValueError(f"GitHub size mismatch: {name}")
        if checksum(folder / name) != hashes[name]:
            raise ValueError(f"download digest mismatch: {name}")
    return sorted(present)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", help="version without the leading v")
    parser.add_argument("folder", type=Path, help="folder with the manifest and downloaded files")
    parser.add_argument("--metadata", type=Path, help="GitHub Releases REST API JSON for this release")
    parser.add_argument("--commit", help="expected full target commit SHA")
    state = parser.add_mutually_exclusive_group()
    state.add_argument("--draft", action="store_true", help="require a draft with notes and --commit")
    state.add_argument("--published", action="store_true", help="require a published stable release")
    parser.add_argument("--all", action="store_true", help="require all eight local packages")
    args = parser.parse_args()
    try:
        names = verify(args.folder, args.version, metadata=args.metadata, commit=args.commit,
                       draft=args.draft, published=args.published, require_all=args.all)
    except (KeyError, OSError, TypeError, ValueError, AttributeError) as exc:
        parser.error(str(exc))
    if args.metadata:
        print("Verified GitHub digests for eight packages and SHA256SUMS.txt, plus local sizes")
    for name in names:
        print(f"Verified local file {name}")


if __name__ == "__main__":
    main()
