"""Offline regression tests for DMG packaging."""

import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import notices


class NoticeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def test_compiled_once_and_runtime_must_match(self):
        lib = self.root / "libonnxruntime.a"
        lib.write_bytes(b"expected")
        crate = {"reason": "compiler-artifact", "package_id": "example"}
        link = {"reason": "build-script-executed", "linked_libs": ["static=onnxruntime"],
                "linked_paths": ["native=" + str(self.root)]}
        with patch.object(notices, "RUNTIME_SHA256", notices.digest(lib)):
            self.assertEqual(notices.build_inputs([crate, link, crate]), {"example"})
            lib.write_bytes(b"changed")
            with self.assertRaisesRegex(SystemExit, "Unexpected ONNX Runtime"):
                notices.build_inputs([crate, link])
            with self.assertRaisesRegex(SystemExit, "Unexpected ONNX Runtime"):
                notices.build_inputs([crate])

    def test_verify_download_and_cache(self):
        def download(args, check):
            Path(args[-2]).write_bytes(payload)

        payload = b"good"
        expected = hashlib.sha256(payload).hexdigest()
        with patch.object(notices.subprocess, "run", side_effect=download) as run:
            for _ in range(2):
                self.assertEqual(notices.fetch("https://example.org", expected, self.root), "good")
            self.assertEqual(run.call_count, 1)
            cached = self.root / expected
            cached.write_bytes(b"bad cache")
            payload = b"wrong download"
            with self.assertRaisesRegex(SystemExit, "checksum mismatch"):
                notices.fetch("https://example.org", expected, self.root)
            self.assertEqual(list(self.root.iterdir()), [cached])
            self.assertEqual(cached.read_bytes(), b"bad cache")

    def test_nested_and_missing_texts(self):
        pkg = {"name": "example", "source": "registry+test", "version": "1.0",
               "manifest_path": str(self.root / "Cargo.toml"), "license": "MIT"}
        with self.assertRaisesRegex(SystemExit, "Missing licence text for example"):
            notices.collect({"a"}, {"a": pkg}, self.root)
        nested = self.root / "vendor" / "LICENSE"
        nested.parent.mkdir()
        nested.write_text("nested")
        self.assertEqual(list(notices.crate_texts(self.root)), [("vendor/LICENSE", "nested")])


if __name__ == "__main__":
    unittest.main()
