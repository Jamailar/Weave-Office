"""Offline regression tests for the pre-publication checks."""
import hashlib
import json
from pathlib import Path
import runpy
import tempfile
import unittest


checker = runpy.run_path(str(Path(__file__).with_name("verify-packages.py")))
verify = checker["verify"]


class Packages(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.names = [f"WeaveOffice-1.2.3-{s}" for s in checker["SUFFIXES"]]
        self.files = {n: n.encode() for n in self.names}
        self.manifest = "".join(
            f"{hashlib.sha256(data).hexdigest()}  {n}\n" for n, data in self.files.items()
        ).encode()
        self.files["SHA256SUMS.txt"] = self.manifest
        self.api = {
            "tag_name": "v1.2.3", "target_commitish": "a" * 40, "draft": True,
            "body": "Release notes", "assets": [
                {"name": n, "size": len(data), "state": "uploaded",
                 "digest": "sha256:" + hashlib.sha256(data).hexdigest()}
                for n, data in self.files.items()
            ],
        }
        for name, data in self.files.items():
            (self.root / name).write_bytes(data)

    def check_draft(self, **changes):
        path = self.root / "release.json"
        path.write_text(json.dumps({**self.api, **changes}), encoding="utf-8")
        return verify(self.root, "1.2.3", metadata=path, draft=True, commit="a" * 40)

    def test_full_release_and_individual_download(self):
        self.assertEqual(self.check_draft(), sorted(self.names))
        self.assertEqual(len(verify(self.root, "1.2.3", require_all=True)), 8)
        for name in self.names[1:]:
            (self.root / name).unlink()
        self.assertEqual(self.check_draft(), self.names[:1])
        with self.assertRaises(ValueError):
            verify(self.root, "1.2.3", require_all=True)
        (self.root / self.names[0]).unlink()
        with self.assertRaises(ValueError):
            self.check_draft()

    def test_wrong_version_or_corrupt_file(self):
        with self.assertRaises(ValueError):
            verify(self.root, "1.2.4")
        (self.root / self.names[0]).write_bytes(b"damaged")
        with self.assertRaises(ValueError):
            self.check_draft()

    def test_manifest_must_name_each_package_once(self):
        first, rest = self.manifest.split(b"\n", 1)
        for invalid in [
            rest, self.manifest + first, self.manifest.replace(b"  Weave", b"  ../Weave", 1),
            self.manifest.upper(), self.manifest + b"\n",
        ]:
            (self.root / "SHA256SUMS.txt").write_bytes(invalid)
            with self.assertRaises(ValueError):
                verify(self.root, "1.2.3")

    def test_exact_sizes_include_the_manifest_and_all_local_downloads(self):
        assets = self.api["assets"]
        for i, asset in enumerate(assets):
            for size in [True, 1.5, asset["size"] + 1]:
                wrong = assets.copy()
                wrong[i] = {**asset, "size": size}
                with self.assertRaises(ValueError):
                    self.check_draft(assets=wrong)

    def test_confirm_a_stable_release_after_publication(self):
        path = self.root / "release.json"
        stable = dict(self.api, draft=False, prerelease=False, published_at="2026-06-01T12:00:00Z")
        path.write_text(json.dumps(stable), encoding="utf-8")
        self.assertEqual(verify(self.root, "1.2.3", metadata=path, published=True), sorted(self.names))
        for commit in ["", "main", "b" * 40]:
            with self.assertRaises(ValueError):
                verify(self.root, "1.2.3", metadata=path, published=True, commit=commit)
        for options in [{"draft": True}, {"prerelease": True}, {"published_at": None}]:
            path.write_text(json.dumps({**stable, **options}), encoding="utf-8")
            with self.assertRaises(ValueError):
                verify(self.root, "1.2.3", metadata=path, published=True)
        with self.assertRaises(ValueError):
            verify(self.root, "1.2.3", published=True)
        with self.assertRaises(ValueError):
            verify(self.root, "1.2.3", metadata=path, published=True, draft=True, commit="a" * 40)

    def test_draft_target_notes_upload_status_and_all_server_digests(self):
        assets = self.api["assets"]
        for replacement in [
            {"draft": False}, {"target_commitish": "main"}, {"tag_name": "v1.2.4"},
            {"body": "  "}, {"body": "\n @notes.md"}, {"assets": assets[:-1]},
            {"assets": [*assets[:-1], assets[0]]},
        ]:
            with self.assertRaises(ValueError):
                self.check_draft(**replacement)
        for key, value in [("size", 0), ("digest", "sha256:" + "0" * 64), ("state", "open")]:
            for i in range(len(assets)):
                wrong = assets.copy()
                wrong[i] = {**assets[i], key: value}
                with self.assertRaises(ValueError):
                    self.check_draft(assets=wrong)


if __name__ == "__main__":
    unittest.main()
