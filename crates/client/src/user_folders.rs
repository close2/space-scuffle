//! The folders the system keeps for a user's files, as this program uses them.
//!
//! # Responsibility
//! [`data`] is where the program puts what it records ([`crate::command_log`]) and [`config`] where
//! it keeps what the player chose ([`crate::skirmish::settings`]). Both only name a folder: neither
//! makes it nor looks whether it is there.

use std::ffi::OsString;
use std::path::PathBuf;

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
}
