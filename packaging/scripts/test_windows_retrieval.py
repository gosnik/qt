"""Local retrieval tests. All SSH, PowerShell and SCP operations are mocked."""
import argparse
import hashlib
import importlib.util
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch
import warnings
import zipfile

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))
spec = importlib.util.spec_from_file_location("qt_build_windows", SCRIPTS / "build-windows.py")
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)

VERSION = tomllib.loads((build.ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
STEM = f"qt-{VERSION}-{build.TARGET}"
JOB = "job-012345abcdef"
FILES = ("qt.exe", "qt-cli.exe", "qt.ico", "novels.md",
         "START-HERE.txt", "THIRD-PARTY-NOTICES.txt")


class RetrievalTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.dist = self.root / "dist"
        self.dist.mkdir()
        self.remote = self.root / "release.zip"
        self.package = self.dist / (STEM + ".zip")
        self.checksum = self.dist / (STEM + ".zip.sha256")
        self.package.write_bytes(b"previous package")
        self.checksum.write_bytes(b"previous checksum")
        self.make_zip()
        self.receipt = hashlib.sha256(self.remote.read_bytes()).hexdigest().upper()
        self.commands = []

    def make_zip(self, names=FILES):
        with warnings.catch_warnings():
            warnings.simplefilter("ignore", UserWarning)
            with zipfile.ZipFile(self.remote, "w", compression=zipfile.ZIP_STORED) as z:
                for name in names:
                    z.writestr(f"{STEM}/{name}", f"payload for {name} unique CRC marker".encode())

    def run_retrieval(self):
        def remote_ps(host, script):
            self.assertEqual(host, "fixture")
            self.assertIn(JOB, script)
            self.commands.append(("powershell", script))
            return self.receipt

        def copy_from_remote(args, **kwargs):
            self.commands.append(tuple(args))
            self.assertEqual(args[0:2], ["scp", "--"])
            self.assertEqual(args[2], f"fixture:qt-release/{JOB}/release.zip")
            self.assertTrue(kwargs.get("check"))
            shutil.copyfile(self.remote, args[3])
            return subprocess.CompletedProcess(args, 0)

        with patch.object(build, "powershell", side_effect=remote_ps), \
             patch.object(build.subprocess, "run", side_effect=copy_from_remote), \
             patch.object(build.subprocess, "check_output", side_effect=AssertionError("unexpected SSH")):
            build.release("fixture", self.dist, retrieve_job=JOB)

    def assert_preserved(self):
        self.assertEqual(self.package.read_bytes(), b"previous package")
        self.assertEqual(self.checksum.read_bytes(), b"previous checksum")
        self.assertEqual(set(self.dist.iterdir()), {self.package, self.checksum})

    def test_success_verifies_and_replaces_pair_without_remote_cleanup(self):
        self.run_retrieval()
        self.assertEqual(self.package.read_bytes(), self.remote.read_bytes())
        self.assertEqual(self.checksum.read_text(encoding="ascii"),
                         f"{self.receipt.lower()}  {self.package.name}\n")
        self.assertEqual(set(self.dist.iterdir()), {self.package, self.checksum})
        self.assertEqual(len(self.commands), 2)
        self.assertIn("Get-Content", self.commands[0][1])
        self.assertNotIn("Remove-Item", self.commands[0][1])

    def test_wrong_sha_preserves_existing_outputs(self):
        self.receipt = "0" * 64
        with self.assertRaises((RuntimeError, ValueError)):
            self.run_retrieval()
        self.assert_preserved()

    def test_missing_or_malformed_receipt_preserves_outputs(self):
        for receipt in ("", "not-a-hash", "f" * 63, "f" * 65, "g" * 64):
            with self.subTest(receipt=receipt):
                self.receipt = receipt
                with self.assertRaises((RuntimeError, ValueError)):
                    self.run_retrieval()
                self.assert_preserved()

    def test_remote_receipt_or_copy_failure_preserves_outputs(self):
        for failure in ("receipt", "copy"):
            with self.subTest(failure=failure):
                error = subprocess.CalledProcessError(1, ["mock", failure])
                with (
                    patch.object(build, "powershell", side_effect=error if failure == "receipt" else None,
                                 return_value=self.receipt),
                    patch.object(build.subprocess, "run", side_effect=error) as copy,
                ):
                    with self.assertRaises(subprocess.CalledProcessError):
                        build.release("fixture", self.dist, retrieve_job=JOB)
                    self.assertEqual(copy.call_count, 0 if failure == "receipt" else 1)
                self.assert_preserved()

    def test_crc_failure_with_matching_archive_sha_preserves_outputs(self):
        data = self.remote.read_bytes()
        marker = b"payload for qt.exe unique CRC marker"
        self.assertEqual(data.count(marker), 1)
        self.remote.write_bytes(data.replace(marker, b"X" + marker[1:]))
        self.receipt = hashlib.sha256(self.remote.read_bytes()).hexdigest()
        with self.assertRaises((RuntimeError, ValueError, zipfile.BadZipFile)):
            self.run_retrieval()
        self.assert_preserved()

    def test_missing_duplicate_extra_or_wrong_root_entries_rejected(self):
        for names in (FILES[:-1], FILES + ("qt.exe",), FILES + ("extra.txt",)):
            with self.subTest(names=names):
                self.make_zip(names)
                self.receipt = hashlib.sha256(self.remote.read_bytes()).hexdigest()
                with self.assertRaises((RuntimeError, ValueError, zipfile.BadZipFile)):
                    self.run_retrieval()
                self.assert_preserved()
        with zipfile.ZipFile(self.remote, "w") as z:
            for name in FILES:
                z.writestr(f"wrong-root/{name}", b"content")
        self.receipt = hashlib.sha256(self.remote.read_bytes()).hexdigest()
        with self.assertRaises((RuntimeError, ValueError, zipfile.BadZipFile)):
            self.run_retrieval()
        self.assert_preserved()

    def test_invalid_job_ids_rejected_at_cli_before_remote_access(self):
        for job in ("job-ABCDEF012345", "job-123", "job-012345abcdef0",
                    "../job-012345abcdef", "job-012345abcdeg", "job-012345abcdef;echo"):
            with self.subTest(job=job):
                with self.assertRaises((argparse.ArgumentTypeError, ValueError)):
                    build.job_id(job)
                result = subprocess.run(
                    [sys.executable, str(SCRIPTS / "build-windows.py"), "--retrieve", job,
                     "--dist", str(self.root / "unused")],
                    env={"PATH": ""}, capture_output=True, text=True, timeout=10,
                )
                self.assertEqual(result.returncode, 2)
                self.assertIn("12 lowercase hex digits", result.stderr)
                self.assertFalse((self.root / "unused").exists())
        self.assertEqual(build.job_id(JOB), JOB)


if __name__ == "__main__":
    unittest.main()
