"""Builds the game for the system this runs on and packs it for somebody who has neither Rust nor the repository.

Writes a folder and a zip archive of it, `space-scuffle-<version>-<commit>-<system>`, holding the release client,
a file to start it with (`play`, `play.command` or `play.bat`), the assets the client reads and the licence texts.
Only committed files of `assets/` are taken. The packed program must then name the same content identity as it
does with the repository's assets, or no archive is written. Nothing is uploaded here; the workflow
`client-platforms.yml` keeps the Windows and macOS archives it makes as downloads of its run.

Usage: python3 tools/package/package.py [--out DIRECTORY]
Needs what building the client needs, and Python 3.9 or later; standard library only.
"""

import argparse
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path, PurePosixPath

NAME = "space-scuffle"
GUIDE = "docs/guides/play-with-a-friend.md"
# A fresh Windows opens a .txt file with a double-click, a .md file not always.
GUIDE_COPY = "play-with-a-friend.txt"
# Where GitHub keeps the packages that the workflow made.
DOWNLOADS = "https://github.com/close2/space-scuffle/actions/workflows/client-platforms.yml"

# What the client never opens. Everything else under assets/ is packed, so a new kind of file arrives by itself.
DEVELOPMENT_ONLY = (
    "ai_keyframes/",  # pictures the clips were generated from
    "source_art/",  # pictures the terrain textures were baked from
    "captures/",  # scripts of the capture tools
    "media/veo_",  # requests and budget of the media generator
    "media/media_repository.ron",  # where raw media live
)

# Files that are compressed already; deflating them again costs minutes and saves next to nothing.
COMPRESSED = (".png", ".jpg", ".ktx2", ".ogg")

# Licences that ask for nothing beside a program without its source: Boost's exempts machine-executable code.
NO_TEXT_NEEDED = ("CC0-1.0", "BSL-1.0")

LICENCE_FILE = re.compile(r"licen[cs]e|copying|notice|copyright|(^|[-_.])[ou]fl", re.IGNORECASE)

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
"""

# The game keeps the log of its last starts beside its settings (crates/client/src/log_file). A crash leaves no word
# in it, so the start file writes the code of every failure into the newest, unless that one was there before: then
# the game did not get as far as making one. It names the file without the user's name, which the screen shows else.
# What a player of a match reads first after a crash: the other game waits OUTAGE_LIMIT (crates/lockstep/src/session.rs).
# It stands in a batch file and in a shell script as it is, so it has none of " ! % ( ) & $ ` and no backslash.
FRIEND_WAITS = (
    "If you were in a match with a friend, start the game again now: it offers the way back, "
    "and your friend's game waits up to ten minutes."
)

START_SCRIPT = """#!/bin/sh
# Starts the game from any directory, and says what to do and which file to send when it failed.
cd "$(dirname "$0")" || exit 1
newest_log() {
    for log in "{logs}"/log-*.txt; do :; done
    [ -f "$log" ] && echo "$log"
}
before=$(newest_log)
./space-scuffle --play "$@"
status=$?
if [ "$status" -ne 0 ]; then
    # With code 3 the game has said itself what to do (NO_GRAPHICS_EXIT_CODE): it did not crash.
    if [ "$status" -ne 3 ]; then
        echo
        echo "{friend}"
        echo "The game stopped by itself, with code $status."
        echo "If it did not start at all, {advice}, restart the computer and try again."
    fi
    log=$(newest_log)
    if [ -n "$log" ] && [ "$log" != "$before" ]; then
        echo "If that does not help, or if it stopped while you played, send us this file:"
        case $log in
            "$HOME"/*) echo "~${log#"$HOME"}" ;;
            *) echo "$log" ;;
        esac
{find}        { echo "The game ended with code $status." >>"$log"; } 2>/dev/null ||
            echo "Tell us the code $status too: it could not be written into the file."
    else
        echo "If that does not help, or if it stopped while you played, send us the text above."
    fi
fi >&2
exit "$status"
""".replace("{friend}", FRIEND_WAITS)

# Per system: the start file, its text, and what a player there must know before the first start.
START = {
    "linux": (
        "play",
        START_SCRIPT.replace("{advice}", "update the graphics driver (it must offer Vulkan)").replace(
            "{logs}", "${XDG_CONFIG_HOME:-$HOME/.config}/space-scuffle"
        ).replace("{find}", ""),
        "Start `play`. The graphics driver must offer Vulkan. If the system reports a missing GLIBC version, it is\n"
        "older than the one the game was built on.\n",
    ),
    "macos": (
        "play.command",
        START_SCRIPT.replace("{advice}", "update macOS").replace(
            "{logs}", "$HOME/Library/Application Support/space-scuffle"
        ).replace("{find}", '        echo "To find it: in the Finder choose Go, Go to Folder, and paste that line."\n'),
        """1. You need a Mac with an Apple chip (M1 or newer). An Intel Mac cannot run this package.
2. Unpack the zip file with a double-click, if your browser has not done it already.
3. The game is not signed, so macOS refuses to open what you downloaded. Where it says so, press "Done", not
   "Move to Trash". Open Terminal and type this line, with a space at the end:

   xattr -dr com.apple.quarantine

   Do not press Return yet: drag this folder into the window first, then press Return.
   This takes away the mark "downloaded from the internet" from the files in this folder, and from no others.
4. Double-click "play.command". A Terminal window opens beside the game; leave it open.
5. If macOS asks whether space-scuffle may accept incoming connections or find devices on your network, allow it.

Instead of step 3 you can try to open play.command, and after each refusal press "Done", go to System Settings,
"Privacy & Security", and press "Open Anyway". A second box asks again: press "Open Anyway" there too, not
"Move to Trash", then type your Mac's password. Since macOS 15 a right-click and "Open" no longer gets past the
refusal.
The automatic test starts this package on a Mac, but without that mark: nobody has tried these steps on a
person's Mac.

On a Mac laptop, hold fn as well for the keys F1 to F4, unless you have changed that keyboard setting.
""",
    ),
    "windows": (
        "play.bat",
        # A crash of Windows' own kind ends with a negative status, which `if errorlevel 1` does not see.
        # Opened from inside the zip, Explorer unpacks the start file alone.
        # Without delayed expansion a "!" in a folder's name is a letter like any other.
        "\r\n".join((
            "@echo off",
            "rem Starts the game from any directory; the window stays open when it failed.",
            "setlocal DisableDelayedExpansion",
            'if not exist "%~dp0space-scuffle.exe" goto unpack',
            "call :newest before",
            '"%~dp0space-scuffle.exe" --play %*',
            "set code=%errorlevel%",
            'if "%code%"=="0" exit /b 0',
            "call :newest log",
            'if "%log%"=="%before%" set "log="',
            # With this code the game has said itself what to do (NO_GRAPHICS_EXIT_CODE).
            'if "%code%"=="3" goto send',
            "echo.",
            "echo " + FRIEND_WAITS,
            "echo The game stopped by itself, with code %code%.",
            "echo If it did not start at all, update the graphics driver, restart the computer and try again.",
            ":send",
            "if not defined log goto picture",
            "echo If that does not help, or if it stopped while you played, send us this file:",
            "echo %%APPDATA%%\\space-scuffle\\%log%",
            "echo To find it, paste %%APPDATA%%\\space-scuffle into the address bar of the Explorer and press Enter.",
            '2>nul (>>"%APPDATA%\\space-scuffle\\%log%" echo The game ended with code %code%.) || '
            "echo Tell us the code %code% too: it could not be written into the file.",
            "goto wait",
            ":picture",
            "echo If that does not help, or if it stopped while you played, send us a picture of this window.",
            "echo Your Windows user name may be in it: cover it if you like.",
            ":wait",
            "pause",
            "exit /b %code%",
            ":unpack",
            'echo Unpack the whole archive first: right-click the zip file, choose "Extract All",',
            "echo then open play.bat in the new folder.",
            "pause",
            "exit /b 1",
            # The names sort by time, so the last one is the newest.
            ":newest",
            'set "%1="',
            # The shell that runs `dir` puts the folder in: a "%" in its name would not survive being read twice.
            """for /f "delims=" %%f in ('dir /b /on "%%APPDATA%%\\space-scuffle\\log-*.txt" 2^>nul') """
            'do set "%1=%%f"',
            "exit /b 0",
            "",
        )),
        """1. Unpack the whole archive first: right-click the zip file and choose "Extract All". Starting the game from
   inside the zip does not work. Open the new folder, and the folder inside it.
2. Double-click "play" (the file play.bat, of the type "Windows Batch File"). Do not start "space-scuffle"
   itself: that opens a test screen instead of the game.
3. The game is not signed, so Windows may warn before the first start. In a blue box "Windows protected your
   PC", click "More info", then "Run anyway". In a box "Open File - Security Warning", click "Run".
   If Windows says that Smart App Control blocked it, there is no button to run it anyway: the game then
   starts only with Smart App Control switched off (Windows Security, "App & browser control"). That switch
   protects the whole computer, so it is your decision.
4. A black window with text opens beside the game. Leave it open: closing it ends the game.
5. If you host a match, Windows asks whether the firewall should let space-scuffle in. Allow it for private
   networks. If your friend still cannot connect, Windows may take your home network for a public one: in
   Settings, "Network & internet", open your connection and choose "Private network". If you clicked "Cancel"
   at the question, allow space-scuffle in Windows Security, "Firewall & network protection", "Allow an app
   through firewall".

The game needs Windows 10 or 11 (64-bit) and a graphics card with DirectX 12 or Vulkan. There is nothing else
to install. The game tries Vulkan first and takes DirectX 12 by itself if the Vulkan driver fails. If neither
works, the black window stays and says why; a newer graphics driver may help.
""",
    ),
}

# Per system: how a player gets to the folder of the logs.
LOGS = {
    "linux": "  ~/.config/space-scuffle",
    "macos": "  ~/Library/Application Support/space-scuffle\n(in the Finder: Go, Go to Folder, and paste that line)",
    "windows": "  %APPDATA%\\space-scuffle\n(paste that line into the address bar of the Explorer and press Enter)",
}


class PackageError(Exception):
    """Why no package can be made."""


def run(command, **options):
    """The standard output of `command`; its messages go to the terminal."""
    done = subprocess.run(command, stdout=subprocess.PIPE, encoding="utf-8", check=False, **options)
    if done.returncode != 0:
        raise PackageError(f"`{' '.join(map(str, command[:4]))} …` ended with status {done.returncode}")
    return done.stdout


def system_name():
    """`linux`, `macos` or `windows`."""
    name = {"Linux": "linux", "Darwin": "macos", "Windows": "windows"}.get(platform.system())
    if name is None:
        raise PackageError(f"no package is known for {platform.system()}")
    return name


def shipped_assets(tracked):
    """Of the asset files `tracked`, relative to assets/ and written with `/`, those the client reads, sorted."""
    known = set(tracked)

    def needed(name):
        if name.startswith(DEVELOPMENT_ONLY) or name.endswith("_tiled_preview.png"):
            return False
        # The client never opens the PNG master of an atlas that has a GPU file.
        return not (name.endswith(".png") and name[: -len(".png")] + ".ktx2" in known)

    return sorted(name for name in known if needed(name))


def build_client(root, system, commit):
    """Builds the release client, whose log names `commit`, and returns its path."""
    cargo_home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    sysroot = run(["rustc", "--print", "sysroot"], cwd=root).strip()
    # Panic messages name source files: keep this machine's directories out of them. The last match counts.
    renamed = {Path.home(): "home", cargo_home: "cargo", sysroot: "rust", root: NAME}
    flags = [f"--remap-path-prefix={directory}={name}" for directory, name in renamed.items()]
    if system == "windows":
        # A player's Windows may lack the Visual C++ runtime.
        flags += ["-C", "target-feature=+crt-static"]
    environment = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags), "SPACE_SCUFFLE_COMMIT": commit}
    command = "cargo build --release --locked -p client --bin client --message-format json-render-diagnostics"
    for line in run(command.split(), cwd=root, env=environment).splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] == "client":
            return Path(message["executable"])
    raise PackageError("cargo named no client executable")


def licence_files(directory):
    """The licence texts of the crate in `directory`: its own, and those of the fonts it embeds."""
    own = [path for path in sorted(directory.iterdir()) if LICENCE_FILE.search(path.name)]
    nested = [path for path in own if path.is_dir()]
    texts = [path for path in own if path.is_file()]
    for folder in nested:
        texts += sorted(path for path in folder.rglob("*") if path.is_file())
    fonts = directory / "fonts"
    if fonts.is_dir():
        # Hack's licence is `Hack-Regular.txt`, so every text beside a font counts.
        extra = [path for path in sorted(fonts.iterdir()) if path.suffix == ".txt" or LICENCE_FILE.search(path.name)]
    else:
        extra = []
    return texts, extra


def crate_licences(crates, apache):
    """The licence texts of `crates`, `cargo metadata` packages, as one text; each distinct text stands once."""
    holders = {}
    overview = []
    for crate in crates:
        name = f"{crate['name']} {crate['version']}"
        licence = crate["license"] or "see its licence file"
        overview.append(f"{name}: {licence}")
        own, fonts = licence_files(Path(crate["manifest_path"]).parent)
        texts = [(name, path.read_text(encoding="utf-8", errors="replace")) for path in own]
        texts += [(f"{name} ({path.name})", path.read_text(encoding="utf-8", errors="replace")) for path in fonts]
        if not own:
            # Published without its licence text: the standard text of a licence it offers.
            if "Apache-2.0" in licence:
                texts.append((name, apache))
            elif "MIT" in licence:
                holder = ", ".join(crate["authors"]) or f"the {name} authors"
                texts.append((name, f"Copyright (c) {holder}\n\n{MIT}"))
            elif licence not in NO_TEXT_NEEDED:
                raise PackageError(f"{name} ({licence}) carries no licence text; add one to {Path(__file__).name}")
        for covered, text in texts:
            holders.setdefault(text.replace("\r\n", "\n").strip("\n"), []).append(covered)
    parts = ["The game contains these libraries, under these licences:\n\n" + "\n".join(overview)]
    parts += [f"{'=' * 100}\nFor {', '.join(dict.fromkeys(names))}:\n\n{text}" for text, names in holders.items()]
    return "\n\n".join(parts) + "\n"


def linked_crates(root, metadata):
    """The packages of other people that are linked into the client on this system, sorted."""
    tree = "cargo tree -p client -e normal,no-proc-macro --prefix none --format {p} --locked"
    linked = {tuple(line.split()[:2]) for line in run(tree.split(), cwd=root).splitlines() if line.strip()}
    own = set(metadata["workspace_members"])
    crates = [
        package
        for package in metadata["packages"]
        if (package["name"], "v" + package["version"]) in linked and package["id"] not in own
    ]
    return sorted(crates, key=lambda crate: (crate["name"], crate["version"]))


def write_licences(folder, root, libraries):
    """Puts the licence of the game, of its libraries, the text `libraries`, and of Rust's into `folder`."""
    shutil.copyfile(root / "LICENSE", folder / "LICENSE.txt")
    licences = folder / "licences"
    licences.mkdir()
    (licences / "libraries.txt").write_text(libraries, encoding="utf-8")
    sysroot = Path(run(["rustc", "--print", "sysroot"], cwd=root).strip())
    standard = sysroot / "share/doc/rust/COPYRIGHT-library.html"
    if not standard.is_file():
        raise PackageError("the Rust toolchain lacks the licence texts of its standard library")
    shutil.copyfile(standard, licences / "rust-standard-library.html")


def readme(title, commit, system):
    """The first text a player reads on `system`; `commit` names the version."""
    note = START[system][2]
    return f"""{title}

{note}
PLAYING WITH A FRIEND
To play against somebody on another computer, read {GUIDE_COPY}. Both need the same version of the game;
their systems may differ. This package is version {commit}: your friend's folder name must contain the same.

IF SOMETHING GOES WRONG
The game writes what happens into a text file, and keeps those of the last five starts. Send us the newest file,
of both players if you played with a friend. They lie in this folder, with names that begin with "log-":
{LOGS[system]}
The time in a name is that of Greenwich (UTC). Your user name, whole internet addresses and what would let somebody
into a match are not in it.

GETTING THE GAME FOR WINDOWS OR FOR A MAC
1. Sign in at github.com. A free account is enough; without one there is no download.
2. Open {DOWNLOADS}
3. Click the newest entry with a green check mark that has a list "Artifacts" at the bottom of its page.
4. In that list, click the file with "windows" or "macos" in its name. It is large (about 860 MB).
Friends take their files from the same entry: then both have the same version.

LICENCES
The game is under the licence in LICENSE.txt. The texts for the libraries in it are in licences/, that of the
font Barlow Semi Condensed is beside it in assets/fonts/. Where the clips, pictures and models come from is told
by the provenance.ron files beside them, and where the sounds come from by assets/audio/origins.json.
"""


def content_identity(program, assets=None):
    """What `program` compares with another player's, with its own assets or with those in `assets`."""
    outside = {"SPACE_SCUFFLE_ASSETS", "CARGO_MANIFEST_DIR"}
    environment = {key: value for key, value in os.environ.items() if key not in outside}
    if assets is not None:
        environment["SPACE_SCUFFLE_ASSETS"] = str(assets)
    # From the parent directory: what lies in the current one must not matter.
    return run([str(program), "--content-identity"], cwd=program.parent.parent, env=environment)


def write_archive(folder):
    """Packs `folder` beside itself and returns the archive; start files stay executable."""
    archive = folder.with_name(folder.name + ".zip")
    with zipfile.ZipFile(archive, "w") as packed:
        for path in sorted(path for path in folder.rglob("*") if path.is_file()):
            stored = path.suffix in COMPRESSED
            kind = zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED
            packed.write(path, path.relative_to(folder.parent).as_posix(), compress_type=kind)
    return archive


def summary(archive):
    """What the archive weighs, which parts of it weigh most, in MB, and the longest path inside it."""
    sizes = {}
    longest = ""
    with zipfile.ZipFile(archive) as packed:
        for entry in packed.infolist():
            # Windows' own unpacking ends at 260 characters, the folder the player downloads to included.
            longest = max(longest, entry.filename, key=len)
            parts = PurePosixPath(entry.filename).parts[1:]
            clips = parts[:2] == ("assets", "textures") and entry.filename.endswith(".ktx2")
            part = "clips of the video look" if clips else "/".join(parts[:2]) if parts[0] == "assets" else "program"
            sizes[part] = sizes.get(part, 0) + entry.compress_size
    lines = [f"{archive}: {archive.stat().st_size / 1e6:.0f} MB"]
    lines += [f"  {size / 1e6:7.1f} MB  {part}" for part, size in sorted(sizes.items(), key=lambda item: -item[1])]
    lines.append(f"longest path inside: {len(longest)} characters, {longest}")
    return "\n".join(lines)


def make_package(out):
    """Builds, fills, checks and packs one package under `out`; returns the archive."""
    system = system_name()
    root = Path(run(["git", "rev-parse", "--show-toplevel"], cwd=Path(__file__).parent).strip())
    metadata = json.loads(run("cargo metadata --format-version 1 --locked".split(), cwd=root))
    version = next(package["version"] for package in metadata["packages"] if package["name"] == "client")
    commit = run(["git", "rev-parse", "--short=9", "HEAD"], cwd=root).strip()
    if run(["git", "status", "--porcelain", "--untracked-files=no"], cwd=root).strip():
        commit += "-modified"
    machine = {"amd64": "x86_64"}.get(platform.machine().lower(), platform.machine().lower())
    title = f"{NAME}-{version}-{commit}-{system}-{machine}"

    # Before the long build, because a library without a licence text ends here.
    libraries = crate_licences(linked_crates(root, metadata), (root / "LICENSE").read_text(encoding="utf-8"))
    client = build_client(root, system, commit)
    folder = out / title
    if folder.exists():
        shutil.rmtree(folder)
    folder.mkdir(parents=True)
    program = folder / (NAME + client.suffix)
    shutil.copy2(client, program)
    tracked = run(["git", "ls-files", "-z", "."], cwd=root / "assets").split("\0")
    for name in shipped_assets(filter(None, tracked)):
        target = folder / "assets" / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root / "assets" / name, target)
    start, script, _ = START[system]
    (folder / start).write_bytes(script.encode())
    (folder / start).chmod(0o755)
    (folder / "README.txt").write_text(readme(title, commit, system), encoding="utf-8")
    shutil.copyfile(root / GUIDE, folder / GUIDE_COPY)
    write_licences(folder, root, libraries)

    identity = content_identity(program)
    if identity != content_identity(program, root / "assets"):
        raise PackageError("the package would not be let into a match with the repository's own build")
    print(identity.strip())
    return write_archive(folder)


def main():
    """Makes the package the command line asks for."""
    parser = argparse.ArgumentParser(description="Packs the game for a player without Rust or the repository.")
    parser.add_argument("--out", type=Path, default=Path("target/package"), help="default: target/package")
    try:
        print(summary(make_package(parser.parse_args().out.resolve())))
    except (PackageError, OSError) as error:
        sys.exit(f"no package: {error}")


if __name__ == "__main__":
    main()
