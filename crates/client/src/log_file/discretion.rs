//! What a log that is sent to somebody must not tell.
//!
//! # Responsibility
//! [`Discretion::tidy`] goes over every line of the log file, whoever wrote it: the user's folder becomes
//! `~`, because it has their name in it, and an address on the internet is cut to its beginning. So a new
//! line in the log, or an error text of a library, cannot give either away.
//!
//! Secrets are not looked for here, because nothing tells them from other numbers. They are kept out where
//! they are: `lockstep::MatchKey` prints as nothing, and a ticket's file has a name of its own.

use std::net::{Ipv4Addr, Ipv6Addr};

/// What the folder with all users' folders is called, and the separator that ends the user's name. Within
/// quotes a log line has a backslash twice.
const USERS: [(&str, &str); 4] = [
    ("\\\\Users\\\\", "\\\\"),
    ("\\Users\\", "\\"),
    ("/Users/", "/"),
    ("/home/", "/"),
];

/// Takes out of the log what is nobody's business. See the [module docs](self).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discretion {
    /// The user's folder in every way it may be written.
    homes: Vec<String>,
}

impl Discretion {
    /// For the user who runs this program.
    #[must_use]
    pub fn of_this_user() -> Self {
        let homes = ["HOME", "USERPROFILE"].map(|name| std::env::var(name).unwrap_or_default());
        Self::of(&homes.each_ref().map(String::as_str))
    }

    /// For a user whose files are in `homes`. An empty text and the root of a disk are no such folder.
    #[must_use]
    pub fn of(homes: &[&str]) -> Self {
        let mut all = Vec::new();
        for home in homes {
            let home = home.trim_end_matches(['/', '\\']);
            if home.len() > "C:".len() {
                all.extend([
                    home.replace('\\', "\\\\"),
                    home.replace('\\', "/"),
                    home.to_owned(),
                ]);
            }
        }
        Self { homes: all }
    }

    /// `line` without the user's name in paths and without whole addresses.
    #[must_use]
    pub fn tidy(&self, line: &str) -> String {
        let mut line = line.to_owned();
        for home in &self.homes {
            line = without_home(&line, home);
        }
        for users in USERS {
            line = without_users(&line, users);
        }
        with_short_addresses(&line)
    }
}

/// Where `part` is in `text`, whatever the case of its ASCII letters: Windows does not tell them apart.
fn find(text: &str, part: &str) -> Option<usize> {
    let places = text.as_bytes().windows(part.len());
    let mut places = places.enumerate();
    places
        .find(|(_, bytes)| bytes.eq_ignore_ascii_case(part.as_bytes()))
        .map(|(at, _)| at)
}

/// `line` with `~` for the folder `home`, but not for one whose name only begins the same.
fn without_home(line: &str, home: &str) -> String {
    let mut done = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = find(rest, home) {
        let (before, found) = rest.split_at(at);
        let (found, after) = found.split_at(home.len());
        let goes_on = after.starts_with(|next: char| next.is_alphanumeric() || "_-".contains(next));
        done.push_str(before);
        done.push_str(if goes_on { found } else { "~" });
        rest = after;
    }
    done + rest
}

/// `line` with `~` for any folder within one called `users`: a short name (`ANN~1`) or another
/// account's. `separator` ends the user's name.
fn without_users(line: &str, (users, separator): (&str, &str)) -> String {
    let mut done = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = find(rest, users) {
        let (before, found) = rest.split_at(at);
        let (found, after) = found.split_at(users.len());
        // No name has one of these in it, and one with a space is only sure to go on up to a separator.
        let end = after
            .find(['/', '\\', '"', '\'', ':', '\n', '<', '>', '|', ')'])
            .unwrap_or(after.len());
        let (name, _) = after.split_at(end);
        let end = if after.split_at(end).1.starts_with(separator) {
            end
        } else {
            name.find(char::is_whitespace).unwrap_or(end)
        };
        if end == 0 || name.starts_with(char::is_whitespace) {
            done.push_str(before);
            done.push_str(found);
            rest = after;
            continue;
        }
        let drive = before.len().saturating_sub("C:".len());
        let is_drive = |it: &str| it.ends_with(':') && it.starts_with(|c: char| c.is_alphabetic());
        done.push_str(match before.get(drive..) {
            Some(it) if is_drive(it) => before.split_at(drive).0,
            _ => before,
        });
        done.push('~');
        rest = after.split_at(end).1;
    }
    done + rest
}

/// `line` with the first two parts of every IPv4 address and the first group of every IPv6 address.
fn with_short_addresses(line: &str) -> String {
    let is_part = |it: char| it.is_ascii_hexdigit() || it == ':' || it == '.';
    let mut done = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find(is_part) {
        let (before, run) = rest.split_at(start);
        let (run, after) = run.split_at(run.find(|it| !is_part(it)).unwrap_or(run.len()));
        done.push_str(before);
        // `ron::de` is no address.
        let is_word =
            done.ends_with(char::is_alphanumeric) || after.starts_with(char::is_alphanumeric);
        match short_v6(run).filter(|_| !is_word) {
            Some(short) => done.push_str(&short),
            None => push_short_v4(&mut done, run),
        }
        rest = after;
    }
    done + rest
}

/// The IPv6 address `run` cut short, perhaps with the sentence's colon or full stop behind it.
fn short_v6(run: &str) -> Option<String> {
    let bare = run.strip_suffix([':', '.']).unwrap_or(run);
    let (address, end) = [(run, ""), (bare, run.strip_prefix(bare).unwrap_or(""))]
        .into_iter()
        .find_map(|(text, end)| Some((text.parse::<Ipv6Addr>().ok()?, end)))?;
    if address.is_loopback() || address.is_unspecified() {
        return Some(run.to_owned());
    }
    let first = run.split(':').next().unwrap_or("");
    Some(format!("{first}:…{end}"))
}

/// Adds `run` to `done`, with every IPv4 address between its colons cut short.
fn push_short_v4(done: &mut String, run: &str) {
    for (index, piece) in run.split(':').enumerate() {
        if index > 0 {
            done.push(':');
        }
        let bare = piece.trim_matches('.');
        match bare.parse::<Ipv4Addr>() {
            Ok(address) if !address.is_loopback() && !address.is_unspecified() => {
                let [first, second, ..] = address.octets();
                done.push_str(&piece.replace(bare, &format!("{first}.{second}.…")));
            }
            _ => done.push_str(piece),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_cut_short_wherever_they_stand() {
        let nobody = Discretion::of(&[]);
        for (line, short) in [
            ("from 203.0.113.77:7250.", "from 203.0.…:7250."),
            ("peer:203.0.113.77, 198.51.100.4", "peer:203.0.…, 198.51.…"),
            ("[2001:db8:1:2::9]:7250", "[2001:…]:7250"),
            ("V6([fe80::1a2b%3]:7250)", "V6([fe80:…%3]:7250)"),
            ("2001:db8::9: refused", "2001:…: refused"),
            ("to 2001:db8::9.", "to 2001:…."),
            ("::ffff:203.0.113.77", ":…"),
        ] {
            assert_eq!(nobody.tidy(line), short);
        }
    }

    #[test]
    fn what_only_looks_like_an_address_stays() {
        let nobody = Discretion::of(&[]);
        for line in [
            "2026-12-30T20:15:30.123456Z  INFO client::effects::decal_table: 25.0.7",
            "Card (Direct3D 12, driver 32.0.15.6094), 12:30:45, ron::de::Error, a::b::c",
            "listening on 127.0.0.1:7250, 0.0.0.0:7250, [::]:7250 and [::1]:7250",
            "0000:01:00.0 ... : :: .",
        ] {
            assert_eq!(nobody.tidy(line), line);
        }
    }

    #[test]
    fn the_users_folder_is_a_tilde_on_every_system() {
        for (home, line, tidy) in [
            (
                "/home/ann",
                "/home/ann/.config, /home/ann: gone",
                "~/.config, ~: gone",
            ),
            (
                "/data/ann/",
                "in /data/ann/x, /data/anna/x",
                "in ~/x, /data/anna/x",
            ),
            (
                "/Users/ann",
                "/Users/ann/Library/Application Support/space-scuffle",
                "~/Library/Application Support/space-scuffle",
            ),
            (
                "C:\\Users\\Ann Lee",
                "c:\\users\\ann lee\\AppData cannot; C:/Users/Ann Lee/x",
                "~\\AppData cannot; ~/x",
            ),
            (
                "C:\\Users\\Ann Lee",
                "\"C:\\\\Users\\\\Ann Lee\\\\AppData\"",
                "\"~\\\\AppData\"",
            ),
            // Not the folder the environment names.
            (
                "",
                "C:\\Users\\ANNLEE~1\\AppData\\Local",
                "~\\AppData\\Local",
            ),
            (
                "",
                "D:\\\\Users\\\\Ann Lee\\\\x and /home/bob is",
                "~\\\\x and ~ is",
            ),
            (
                "/",
                "/usr/share /home/ /Users/",
                "/usr/share /home/ /Users/",
            ),
        ] {
            assert_eq!(Discretion::of(&[home]).tidy(line), tidy);
        }
    }
}
