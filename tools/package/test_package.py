"""Tests of package.py that need no build: which files go in, the licence texts, the start file, the archive.

Usage: python3 -m unittest discover -s tools/package
"""

import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

import package

ROOT = Path(__file__).resolve().parents[2]


def tracked_assets():
    """The committed files of assets/."""
    listed = subprocess.run(["git", "ls-files", "-z", "."], cwd=ROOT / "assets", capture_output=True, check=True)
    return [name for name in listed.stdout.decode().split("\0") if name]


class ShippedAssets(unittest.TestCase):
    """Nothing the client reads is missing, and nothing else weighs the archive down."""

    def test_a_master_picture_goes_only_without_its_gpu_file(self):
        files = ["textures/a.png", "textures/a.ktx2", "textures/a.flipbook.ron", "textures/b.png"]
        kept = ["textures/a.flipbook.ron", "textures/a.ktx2", "textures/b.png"]
        self.assertEqual(package.shipped_assets(files), kept)

    def test_what_decides_a_match_and_every_look_goes_whole(self):
        tracked = tracked_assets()
        shipped = set(package.shipped_assets(tracked))
        whole = ("catalog/", "opponents/", "maps/", "scenarios/", "shaders/", "models/", "effects/", "fonts/")
        for name in tracked:
            if name.startswith(whole) or name.endswith(".ktx2"):
                self.assertIn(name, shipped)
        # The client reads the list of placeholders and checks it against the required set.
        self.assertLessEqual({"media/interim_placeholders.ron", "media/required_set.ron"}, shipped)

    def test_every_development_only_rule_still_names_something(self):
        tracked = tracked_assets()
        for start in package.DEVELOPMENT_ONLY:
            self.assertTrue(any(name.startswith(start) for name in tracked), start)


class Licences(unittest.TestCase):
    """Every library's licence goes along, also when its crate forgot the text."""

    def crate(self, directory, name, licence, files):
        """A crate package `name` holding `files`."""
        folder = Path(directory) / name
        for file, text in files.items():
            (folder / file).parent.mkdir(parents=True, exist_ok=True)
            (folder / file).write_text(text, encoding="utf-8")
        folder.mkdir(exist_ok=True)
        manifest = str(folder / "Cargo.toml")
        return {"name": name, "version": "1.0.0", "license": licence, "authors": ["Ada"], "manifest_path": manifest}

    def test_texts_stand_once_and_missing_ones_are_filled_in(self):
        with tempfile.TemporaryDirectory() as directory:
            text = package.crate_licences(
                [
                    self.crate(directory, "one", "MIT", {"LICENSE-MIT": "same text"}),
                    self.crate(directory, "two", "MIT", {"license.md": "same text\n"}),
                    self.crate(directory, "bare", "MIT", {}),
                    self.crate(directory, "face", "Apache-2.0 AND OFL-1.1", {"fonts/OFL.txt": "font text"}),
                ],
                "apache text",
            )
            self.assertEqual(text.count("same text"), 1)
            self.assertIn("For one 1.0.0, two 1.0.0:", text)
            self.assertIn("Copyright (c) Ada", text)
            for expected in ("For face 1.0.0 (OFL.txt):\n\nfont text", "apache text", "bare 1.0.0: MIT"):
                self.assertIn(expected, text)

    def test_an_unknown_licence_without_a_text_stops_the_package(self):
        with tempfile.TemporaryDirectory() as directory:
            boost = [self.crate(directory, "boost", "BSL-1.0", {})]
            self.assertIn("boost 1.0.0: BSL-1.0", package.crate_licences(boost, "apache text"))
            with self.assertRaises(package.PackageError):
                package.crate_licences([self.crate(directory, "odd", "ISC", {})], "apache text")


class StartAndArchive(unittest.TestCase):
    """The start file finds the program from any directory, also after a trip through the archive."""

    @unittest.skipIf(os.name == "nt", "runs a shell script")
    def test_the_unpacked_start_file_plays_from_elsewhere(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory) / "a package"
            folder.mkdir()
            start, script, _ = package.START["linux"]
            (folder / start).write_text(script, encoding="utf-8")
            echo = f"#!{sys.executable}\nimport json, os, sys\nprint(json.dumps([os.getcwd(), sys.argv[1:]]))\n"
            (folder / package.NAME).write_text(echo, encoding="utf-8")
            for name in (start, package.NAME):
                (folder / name).chmod(0o755)
            archive = package.write_archive(folder)
            with zipfile.ZipFile(archive) as packed:
                modes = {entry.filename: entry.external_attr >> 16 & 0o777 for entry in packed.infolist()}
            self.assertEqual(modes, {f"a package/{name}": 0o755 for name in (start, package.NAME)})
            longest = f"a package/{package.NAME}"
            self.assertIn(f"longest path inside: {len(longest)} characters, {longest}", package.summary(archive))
            printed = package.run([str(folder / start), "--bubble-look", "clear"], cwd="/")
            where, arguments = json.loads(printed)
            self.assertTrue(os.path.samefile(where, folder))
            self.assertEqual(arguments, ["--play", "--bubble-look", "clear"])

    @unittest.skipIf(os.name == "nt", "runs a shell script")
    def test_a_failed_start_ends_in_words_for_a_player(self):
        for system in ("linux", "macos"):
            for end, code in (("exit 101", 101), ("kill -SEGV $$", 139), ("exit 0", 0)):
                with self.subTest(system=system, end=end), tempfile.TemporaryDirectory() as directory:
                    start, script, _ = package.START[system]
                    for name, text in ((start, script), (package.NAME, f"#!/bin/sh\n{end}\n")):
                        (Path(directory) / name).write_text(text, encoding="utf-8")
                        (Path(directory) / name).chmod(0o755)
                    ended = subprocess.run([f"{directory}/{start}"], capture_output=True, text=True, check=False)
                    self.assertEqual(ended.returncode, code)
                    self.assertEqual("If the game did not start, update" in ended.stderr, code != 0)

    @unittest.skipIf(os.name == "nt", "runs a shell script")
    def test_a_failed_start_names_the_log_it_made_and_no_older_one(self):
        folders = {"linux": ".config/space-scuffle", "macos": "Library/Application Support/space-scuffle"}
        for system, logs in folders.items():
            for makes in (True, False):
                with self.subTest(system=system, makes=makes), tempfile.TemporaryDirectory() as directory:
                    logs_folder = Path(directory) / "a home" / logs
                    logs_folder.mkdir(parents=True)
                    (logs_folder / "log-2026-12-29-235959.txt").touch()
                    new = logs_folder / "log-2026-12-30-000000.txt"
                    game = f'#!/bin/sh\n{f"touch '{new}'" if makes else ":"}\nexit 1\n'
                    start, script, _ = package.START[system]
                    for name, text in ((start, script), (package.NAME, game)):
                        (Path(directory) / name).write_text(text, encoding="utf-8")
                        (Path(directory) / name).chmod(0o755)
                    environment = {"PATH": os.environ["PATH"], "HOME": f"{directory}/a home"}
                    ended = subprocess.run(
                        [f"{directory}/{start}"], capture_output=True, text=True, check=False, env=environment
                    )
                    self.assertEqual(f"\n{new}\n" in ended.stderr, makes)
                    self.assertEqual("the text above" in ended.stderr, not makes)
                    self.assertNotIn("2026-12-29", ended.stderr)

    @unittest.skipUnless(os.name == "nt", "runs a batch file")
    def test_the_batch_file_names_the_log_the_game_made_and_no_older_one(self):
        for makes in (True, False):
            with self.subTest(makes=makes), tempfile.TemporaryDirectory() as directory:
                logs = Path(directory) / "Ann (home)" / "space-scuffle"
                logs.mkdir(parents=True)
                (logs / "log-2026-12-29-235959.txt").touch()
                new = logs / "log-2026-12-30-000000.txt"
                start, script, _ = package.START["windows"]
                program = '"%~dp0space-scuffle.exe" --play %*'
                self.assertIn(program, script)
                game = "@echo off\r\n" + (f'type nul > "{new}"\r\n' if makes else "") + "exit /b 7\r\n"
                (Path(directory) / "game.bat").write_bytes(game.encode())
                (Path(directory) / "space-scuffle.exe").touch()
                (Path(directory) / start).write_bytes(script.replace(program, 'call "%~dp0game.bat"').encode())
                ended = subprocess.run(
                    ["cmd", "/c", f"{directory}\\{start}"],
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    text=True,
                    check=False,
                    env={**os.environ, "APPDATA": str(logs.parent)},
                )
                self.assertEqual(ended.returncode, 7, ended.stdout + ended.stderr)
                self.assertIn("ended with an error, code 7", ended.stdout)
                self.assertEqual(f'"{new}"' in ended.stdout, makes, ended.stdout + ended.stderr)
                self.assertNotIn("2026-12-29", ended.stdout)

    def test_every_readme_says_where_the_logs_lie(self):
        for system in package.START:
            text = package.readme("title", "abc", system)
            self.assertIn(package.LOGS[system], text)
            self.assertIn(package.START[system][2], text)

    def test_windows_leaves_the_words_to_a_game_that_has_said_them(self):
        source = (ROOT / "crates/client/src/graphics_start.rs").read_text(encoding="utf-8")
        code = re.search(r"NO_GRAPHICS_EXIT_CODE: u8 = (\d+);", source).group(1)
        self.assertIn(f'if "%code%"=="{code}" goto name\r\n', package.START["windows"][1])


if __name__ == "__main__":
    unittest.main()
