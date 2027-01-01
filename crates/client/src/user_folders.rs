//! The folders the system keeps for a user's files, as this program uses them.
//!
//! # Responsibility
//! [`data`] is where the program puts what it records ([`crate::command_log`]) and [`config`] where
//! it keeps what the player chose ([`crate::skirmish::settings`]). Both only name a folder: neither
//! makes it nor looks whether it is there. [`shown`] writes a path in them without the user's name.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder of this program within each of the user's folders.
const PROGRAM_FOLDER: &str = "space-scuffle";

/// This program's folder for data, or `None` when the environment names no folder of the user's.
#[must_use]
pub fn data() -> Option<PathBuf> {
    of_this_program(data_folder)
}

/// This program's folder for settings, or `None` when the environment names no folder of the user's.
#[must_use]
pub fn config() -> Option<PathBuf> {
    of_this_program(config_folder)
}

/// `path` as a screen may show it: a folder that carries the user's name stands as a sign that the
/// system reads, `~` on Linux and macOS, `%APPDATA%`, `%LOCALAPPDATA%` or `%USERPROFILE%` on
/// Windows. A path that lies elsewhere is shown whole.
#[must_use]
pub fn shown(path: &Path) -> String {
    shown_on(std::env::consts::OS, &|name| std::env::var_os(name), path)
}

/// Reads one variable of the environment.
type Environment<'a> = &'a dyn Fn(&str) -> Option<OsString>;

fn of_this_program(folder: fn(&str, Environment<'_>) -> Option<PathBuf>) -> Option<PathBuf> {
    let folder = folder(std::env::consts::OS, &|name| std::env::var_os(name))?;
    Some(folder.join(PROGRAM_FOLDER))
}

/// The folder `variable` names. A relative one would depend on where the program was started from.
fn named(environment: Environment<'_>, variable: &str) -> Option<PathBuf> {
    environment(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// [`shown`] on the system `os`. It reads the path as text, so it can be told of any system.
fn shown_on(os: &str, environment: Environment<'_>, path: &Path) -> String {
    // The first that fits is taken, so the profile, which holds the other two, stands last.
    let (folders, separators): (&[(&str, &str)], &[char]) = match os {
        "windows" => (
            &[
                ("APPDATA", "%APPDATA%"),
                ("LOCALAPPDATA", "%LOCALAPPDATA%"),
                ("USERPROFILE", "%USERPROFILE%"),
            ],
            &['\\', '/'],
        ),
        _ => (&[("HOME", "~")], &['/']),
    };
    let mut whole = path.display().to_string();
    // Windows writes `\\?\` before a path it has made canonical, as that of the assets is. Before a
    // drive it says nothing, and the Explorer does not take it.
    if let Some(plain) = whole.strip_prefix(r"\\?\").filter(|_| os == "windows") {
        if plain.get(1..2) == Some(":") {
            whole = plain.to_owned();
        }
    }
    for (variable, sign) in folders {
        let folder = environment(variable).unwrap_or_default();
        let folder = folder.to_string_lossy();
        let folder = folder.trim_end_matches(separators);
        // The separator says that the folder itself is meant, not one whose name begins the same.
        let rest = whole
            .strip_prefix(folder)
            .filter(|rest| !folder.is_empty() && rest.starts_with(separators));
        if let Some(rest) = rest {
            return format!("{sign}{rest}");
        }
    }
    whole
}

/// The user's folder for data on the system `os`.
fn data_folder(os: &str, environment: Environment<'_>) -> Option<PathBuf> {
    let path = |variable| named(environment, variable);
    match os {
        "windows" => path("LOCALAPPDATA").or_else(|| path("APPDATA")),
        "macos" => path("HOME").map(|home| home.join("Library/Application Support")),
        _ => path("XDG_DATA_HOME").or_else(|| path("HOME").map(|home| home.join(".local/share"))),
    }
}

/// The user's folder for settings on the system `os`.
fn config_folder(os: &str, environment: Environment<'_>) -> Option<PathBuf> {
    let path = |variable| named(environment, variable);
    match os {
        "windows" => path("APPDATA"),
        "macos" => path("HOME").map(|home| home.join("Library/Application Support")),
        _ => path("XDG_CONFIG_HOME").or_else(|| path("HOME").map(|home| home.join(".config"))),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn the_folders_follow_the_system_and_ignore_relative_paths() {
        // The paths are absolute on the system running the test.
        let root = std::env::temp_dir();
        let [data, config, home] = ["data", "config", "home"].map(|name| root.join(name));
        let folders = |os, variables: &[(&str, &Path)]| {
            let environment = |name: &str| {
                variables
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, path)| path.as_os_str().to_owned())
            };
            [
                data_folder(os, &environment),
                config_folder(os, &environment),
            ]
        };
        let xdg: &[(&str, &Path)] = &[
            ("XDG_DATA_HOME", &data),
            ("XDG_CONFIG_HOME", &config),
            ("HOME", &home),
        ];
        assert_eq!(
            folders("linux", xdg),
            [Some(data.clone()), Some(config.clone())]
        );
        let relative: &[(&str, &Path)] = &[
            ("XDG_DATA_HOME", Path::new("data")),
            ("XDG_CONFIG_HOME", Path::new("config")),
            ("HOME", &home),
        ];
        assert_eq!(
            folders("linux", relative),
            [Some(home.join(".local/share")), Some(home.join(".config"))]
        );
        let support = Some(home.join("Library/Application Support"));
        assert_eq!(folders("macos", xdg), [support.clone(), support]);
        let windows: &[(&str, &Path)] = &[("LOCALAPPDATA", &data), ("APPDATA", &config)];
        assert_eq!(
            folders("windows", windows),
            [Some(data.clone()), Some(config.clone())]
        );
        assert_eq!(
            folders("windows", &windows[1..]),
            [Some(config.clone()), Some(config.clone())]
        );
        assert_eq!(folders("linux", &[]), [None, None]);
    }

    #[test]
    fn a_shown_path_does_not_name_the_user() {
        let shown = |os, variable: &str, folder: &str, path: &str| {
            let environment = |name: &str| (name == variable).then(|| OsString::from(folder));
            shown_on(os, &environment, Path::new(path))
        };
        for (os, home) in [("linux", "/home/ada"), ("macos", "/Users/ada/")] {
            let log = format!("{}/settings/log.txt", home.trim_end_matches('/'));
            assert_eq!(shown(os, "HOME", home, &log), "~/settings/log.txt");
        }
        let roaming = r"C:\Users\Ada\AppData\Roaming";
        let log = r"C:\Users\Ada\AppData\Roaming\space-scuffle\log.txt";
        assert_eq!(
            shown("windows", "APPDATA", roaming, log),
            r"%APPDATA%\space-scuffle\log.txt"
        );
        let local = r"C:\Users\Ada\AppData\Local";
        assert_eq!(
            shown(
                "windows",
                "LOCALAPPDATA",
                local,
                r"C:\Users\Ada\AppData\Local\space-scuffle"
            ),
            r"%LOCALAPPDATA%\space-scuffle"
        );
        // Elsewhere the path is shown whole: also beside a folder whose name only begins the same,
        // and where no folder is named.
        for (folder, path) in [
            ("/home/ada", "/srv/settings/log.txt"),
            ("/home/ada", "/home/adam/log.txt"),
            ("/", "/home/ada/log.txt"),
            ("", "/home/ada/log.txt"),
        ] {
            assert_eq!(shown("linux", "HOME", folder, path), path);
        }
        assert_eq!(
            shown("windows", "APPDATA", roaming, r"D:\log.txt"),
            r"D:\log.txt"
        );
        // An unpacked package lies in the profile, and its assets are named canonically.
        assert_eq!(
            shown(
                "windows",
                "USERPROFILE",
                r"C:\Users\Ada",
                r"\\?\C:\Users\Ada\Downloads\game\assets"
            ),
            r"%USERPROFILE%\Downloads\game\assets"
        );
        for (path, plain) in [
            (r"\\?\D:\game", r"D:\game"),
            (r"\\?\UNC\server\game", r"\\?\UNC\server\game"),
        ] {
            assert_eq!(shown("windows", "APPDATA", roaming, path), plain);
        }
    }
}
