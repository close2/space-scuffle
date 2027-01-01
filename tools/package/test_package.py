"""Tests of package.py that need no build: which files go in, the licence texts, the start file, the archive.

Usage: python3 -m unittest discover -s tools/package
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

import package

ROOT = Path(__file__).resolve().parents[2]

OLD_LOG = "log-2026-12-29-235959.txt"
NEW_LOG = "log-2026-12-30-000000.txt"
# What a game that fails leaves behind.
LOG_ENDINGS = ("a log", "no log", "a locked log")

# A game for Windows that leaves the log `MAKES` names and ends with the code `CODE`, as a crash does.
STAND_IN = """
fn main() {
    let of = |name: &str| std::env::var(name).unwrap();
    if of("MAKES") != "no log" {
        std::fs::write(of("NEW"), "played\\n").unwrap();
        let mut rights = std::fs::metadata(of("NEW")).unwrap().permissions();
        rights.set_readonly(of("MAKES") == "a locked log");
        std::fs::set_permissions(of("NEW"), rights).unwrap();
    }
    std::process::exit(of("CODE").parse().unwrap());
}
"""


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
            for end, code in (("exit 101", 101), ("kill -SEGV $$", 139), ("exit 0", 0), ("exit 3", 3)):
                with self.subTest(system=system, end=end), tempfile.TemporaryDirectory() as directory:
                    start, script, _ = package.START[system]
                    for name, text in ((start, script), (package.NAME, f"#!/bin/sh\n{end}\n")):
                        (Path(directory) / name).write_text(text, encoding="utf-8")
                        (Path(directory) / name).chmod(0o755)
                    ended = subprocess.run([f"{directory}/{start}"], capture_output=True, text=True, check=False)
                    self.assertEqual(ended.returncode, code)
                    self.assert_friend_told_first(ended.stderr, code not in (0, 3))
                    for crash_word in ("stopped by itself", "If it did not start at all, update"):
                        self.assertEqual(crash_word in ended.stderr, code not in (0, 3), ended.stderr)
                    # After the game's own words only what to send us follows.
                    self.assertEqual(ended.stderr.startswith("If that does not help"), code == 3, ended.stderr)

    @unittest.skipIf(os.name == "nt", "runs a shell script")
    def test_a_failed_start_writes_its_code_into_the_log_it_made_and_names_no_older_one(self):
        folders = {"linux": ".config/space-scuffle", "macos": "Library/Application Support/space-scuffle"}
        for system, logs in folders.items():
            for makes in LOG_ENDINGS:
                with self.subTest(system=system, makes=makes), tempfile.TemporaryDirectory() as directory:
                    logs_folder = Path(directory) / "Jürgen's 100% home!" / logs
                    logs_folder.mkdir(parents=True)
                    old, new = (logs_folder / name for name in (OLD_LOG, NEW_LOG))
                    old.touch()
                    writes = 'echo played >"$NEW"'
                    leaves = {"a log": writes, "no log": ":", "a locked log": f'{writes}; chmod 444 "$NEW"'}
                    game = f"#!/bin/sh\n{leaves[makes]}\nkill -SEGV $$\n"
                    start, script, _ = package.START[system]
                    for name, text in ((start, script), (package.NAME, game)):
                        (Path(directory) / name).write_text(text, encoding="utf-8")
                        (Path(directory) / name).chmod(0o755)
                    home = f"{directory}/Jürgen's 100% home!"
                    environment = {"PATH": os.environ["PATH"], "HOME": home, "NEW": str(new)}
                    ended = subprocess.run(
                        [f"{directory}/{start}"], capture_output=True, text=True, check=False, env=environment
                    )
                    self.assertEqual(ended.returncode, 139)
                    self.assert_words(ended.stderr, makes, f"~/{logs}/{NEW_LOG}", "139", "send us the text above")
                    self.assertNotIn("Jürgen", ended.stderr)
                    self.assert_logs(old, new, makes, "139")

    @unittest.skipUnless(os.name == "nt", "runs a batch file")
    def test_the_batch_file_writes_the_code_into_the_log_the_game_made_and_names_no_older_one(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "game.rs"
            source.write_text(STAND_IN, encoding="utf-8")
            program = Path(directory) / "game.exe"
            subprocess.run(["rustc", "-o", str(program), str(source)], cwd=ROOT, check=True)
            # Access violation, a panic, and the end after which the game has said itself what to do.
            for code in (-1073741819, 101, 3):
                for makes in LOG_ENDINGS:
                    with self.subTest(code=code, makes=makes):
                        self.play_batch_file(program, code, makes)

    def play_batch_file(self, program, code, makes):
        """Starts `program`, which ends with `code`, by the batch file, and checks its words and the log."""
        with tempfile.TemporaryDirectory() as directory:
            # Both stand in the paths of a player: what a batch file may take for its own signs.
            folder = Path(directory) / "Zoë & Jürgen's 100% (new) game!"
            settings = Path(directory) / "Jürgen %OS% & (home)!"
            logs = settings / "space-scuffle"
            folder.mkdir()
            logs.mkdir(parents=True)
            old, new = logs / OLD_LOG, logs / NEW_LOG
            old.touch()
            start, script, _ = package.START["windows"]
            (folder / start).write_bytes(script.encode("ascii"))
            shutil.copy(program, folder / f"{package.NAME}.exe")
            # As the Explorer opens a batch file.
            ended = subprocess.run(
                f'cmd /d /c ""{folder / start}""',
                stdin=subprocess.DEVNULL,
                capture_output=True,
                encoding="utf-8",
                errors="backslashreplace",
                check=False,
                env={**os.environ, "APPDATA": str(settings), "CODE": str(code), "MAKES": makes, "NEW": str(new)},
            )
            said = ended.stdout + ended.stderr
            print(f"== code {code}, {makes}\n{said}")
            self.assertEqual(ended.returncode & 0xFFFFFFFF, code & 0xFFFFFFFF, said)
            place = f"%APPDATA%\\space-scuffle\\{NEW_LOG}"
            self.assert_words(said, makes, place, str(code), "send us a picture of this window")
            self.assertEqual(f"The game stopped by itself, with code {code}." in said, code != 3, said)
            self.assert_friend_told_first(said, code != 3)
            self.assertNotIn("rgen", said)
            self.assert_logs(old, new, makes, str(code))

    def assert_friend_told_first(self, said, crashed):
        """After a crash, and only then, the way back into a match stands before every other word."""
        self.assertEqual(f"\n{package.FRIEND_WAITS}\nThe game stopped by itself" in said, crashed, said)
        self.assertEqual(package.FRIEND_WAITS in said, crashed, said)

    def assert_words(self, said, makes, place, code, otherwise):
        """What a player reads after a failure: the file at `place`, or what to send `otherwise`."""
        self.assertEqual(place in said.splitlines(), makes != "no log", said)
        self.assertEqual(otherwise in said, makes == "no log", said)
        self.assertEqual(f"Tell us the code {code} too" in said, makes == "a locked log", said)
        self.assertNotIn(OLD_LOG, said)

    def assert_logs(self, old, new, makes, code):
        """The code is in the log of this start, where it could be written, and in no other."""
        self.assertEqual(old.read_text(encoding="utf-8"), "")
        self.assertEqual(new.exists(), makes != "no log")
        if new.exists():
            last = [] if makes == "a locked log" else [f"The game ended with code {code}."]
            self.assertEqual(new.read_text(encoding="utf-8").splitlines(), ["played", *last])

    def test_every_readme_says_where_the_logs_lie(self):
        for system in package.START:
            text = package.readme("title", "abc", system)
            self.assertIn(package.LOGS[system], text)
            self.assertIn(package.START[system][2], text)

    def test_every_start_file_leaves_the_words_to_a_game_that_has_said_them(self):
        source = (ROOT / "crates/client/src/graphics_start.rs").read_text(encoding="utf-8")
        code = re.search(r"NO_GRAPHICS_EXIT_CODE: u8 = (\d+);", source).group(1)
        self.assertIn(f'if "%code%"=="{code}" goto send\r\n', package.START["windows"][1])
        for system in ("linux", "macos"):
            self.assertIn(f'if [ "$status" -ne {code} ]; then\n', package.START[system][1])

    def test_the_friends_game_waits_as_long_as_the_start_file_says(self):
        source = (ROOT / "crates/lockstep/src/session.rs").read_text(encoding="utf-8")
        seconds = re.search(r"OUTAGE_LIMIT: Duration = Duration::from_secs\((\d+)\);", source).group(1)
        self.assertEqual((seconds, "ten minutes" in package.FRIEND_WAITS), ("600", True))


if __name__ == "__main__":
    unittest.main()
