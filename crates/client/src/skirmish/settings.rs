//! What a player typed and chose, remembered for the next start of the game.
//!
//! # Responsibility
//! [`Remembered`] is what is kept, [`SettingsFile`] the file it is kept in, and [`PlayerStart`] puts
//! it into a client as the defaults of the setup screen and has what is used from then on
//! written back.
//!
//! # The file
//! `settings.ron` in this program's folder for settings ([`user_folders::config`]): one RON map of
//! texts by name. It holds what the setup screen and the match menu show, and no secret. Nothing
//! of it reaches the simulation, and it is sent nowhere; a name goes to another player only when a
//! match is hosted or joined with it.
//!
//! # How it fits
//! ```text
//! start          PlayerStart::apply fills NetScreens::entry, SkirmishSetup::choices, BubbleLook,
//!                UnitHaze and, in a client with sounds, SoundVolume
//! screen opens   open_setup replaces what is not offered; report_unoffered logs it
//! a value used   remember_used writes it: a match started, hosted or joined, a look, haze or volume
//!                chosen
//! ```
//!
//! # Invariants
//! - Only a client that is given a [`SettingsFile`] has these systems. The client program gives one
//!   to a run a person plays; tests and capture tools give none, or one of their own.
//! - No state of the file stops the game or is shown: a field that cannot be used takes its
//!   default, a file that cannot be written stays as it is, and the log says so.
//! - A write changes only the fields that were used, in the file as it is at that moment, and puts
//!   the new file in place whole. So two clients side by side keep each other's fields, unless
//!   both write in the same instant, when the last one wins; and neither reads half a file.
//! - A look or haze named on the command line is never written: it is not chosen in the menu.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use ron::Value;

use super::network::entry::{parse_name, parse_port, JoinAddress};
use super::network::ticket::TicketFolder;
use super::network::view::Role;
use super::network::{NetScreens, Pane};
use super::screen::{match_menu_system, skirmish_setup_screen};
use super::{open_setup, Choices, SetupPhase, SkirmishSetup};
use crate::battle_pipeline::BattleSet;
use crate::bubble_look::BubbleLook;
use crate::graphics_start::GraphicsStart;
use crate::log_file::LogFile;
use crate::sound::volume::SoundVolume;
use crate::unit_haze::UnitHaze;
use crate::user_folders;

/// Name of the file within the program's folder for settings.
const FILE_NAME: &str = "settings.ron";

/// Largest file that is read, in bytes: many times what the fields can hold.
const FILE_LIMIT: u64 = 64 << 10;

/// Most names tried for the file that is written first.
const NAME_ATTEMPTS: u32 = 100;

/// Why the settings cannot be read or written.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// The system names no folder for settings.
    #[error("this system names no folder for the user's settings")]
    NoFolder,
    /// A file or directory cannot be read or written.
    #[error("{}: {source}", user_folders::shown(path))]
    Io {
        /// What was touched.
        path: PathBuf,
        /// Why it failed.
        #[source]
        source: io::Error,
    },
    /// What has the file's name is a directory or the like, or larger than any settings.
    #[error("{} is no settings file", user_folders::shown(.0))]
    NotAFile(PathBuf),
    /// The user made the file read-only.
    #[error("{} is read-only", user_folders::shown(.0))]
    ReadOnly(PathBuf),
    /// The text is not that of a settings file, or only a part of one.
    #[error("the settings are damaged: {0}")]
    Damaged(#[from] ron::error::SpannedError),
    /// The settings cannot be put into words.
    #[error("the settings cannot be written out: {0}")]
    Encode(#[from] ron::Error),
}

/// What is kept from one run of the game to the next. `None` is a value nobody used yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Remembered {
    /// The player's name.
    pub name: Option<String>,
    /// The UDP port the player hosts on.
    pub port: Option<String>,
    /// The address joined last, as typed.
    pub address: Option<String>,
    /// Start loadout of the player.
    pub faction: Option<String>,
    /// Start loadout of the computer opponent.
    pub opponent: Option<String>,
    /// Strength level of the computer opponent.
    pub strength: Option<String>,
    /// Map path relative to the assets root.
    pub map: Option<String>,
    /// Name of the bubbles' look ([`BubbleLook::name`]).
    pub bubble_look: Option<String>,
    /// The page of the setup screen that was used last ([`Pane::name`]).
    pub page: Option<String>,
    /// Name of the haze behind moving units ([`UnitHaze::name`]).
    pub unit_haze: Option<String>,
    /// Name of the volume ([`SoundVolume::name`]).
    pub volume: Option<String>,
}

impl Remembered {
    /// Every field with its name in the file.
    fn fields(&mut self) -> [(&'static str, &mut Option<String>); 11] {
        [
            ("name", &mut self.name),
            ("port", &mut self.port),
            ("address", &mut self.address),
            ("faction", &mut self.faction),
            ("opponent", &mut self.opponent),
            ("strength", &mut self.strength),
            ("map", &mut self.map),
            ("bubble_look", &mut self.bubble_look),
            ("page", &mut self.page),
            ("unit_haze", &mut self.unit_haze),
            ("volume", &mut self.volume),
        ]
    }

    /// Drops the fields no setup screen of this build would take. What is no longer offered is
    /// found out when the screen opens ([`report_unoffered`]).
    fn drop_unusable(&mut self) {
        type Check<'a> = (&'a mut Option<String>, fn(&str) -> bool);
        // Only named, because a name or an address does not belong in a log.
        let checks: [(&str, Check<'_>); 7] = [
            ("name", (&mut self.name, |text| parse_name(text).is_ok())),
            ("port", (&mut self.port, |text| parse_port(text).is_ok())),
            (
                "address",
                (&mut self.address, |text| JoinAddress::parse(text).is_ok()),
            ),
            (
                "bubble_look",
                (&mut self.bubble_look, |text| {
                    text.parse::<BubbleLook>().is_ok()
                }),
            ),
            ("page", (&mut self.page, |text| Pane::named(text).is_some())),
            (
                "unit_haze",
                (&mut self.unit_haze, |text| text.parse::<UnitHaze>().is_ok()),
            ),
            (
                "volume",
                (&mut self.volume, |text| text.parse::<SoundVolume>().is_ok()),
            ),
        ];
        for (name, (field, usable)) in checks {
            if field.take_if(|text| !usable(text)).is_some() {
                warn!("The remembered {name} cannot be used and takes its default");
            }
        }
    }

    /// The remembered picks of the setup screen.
    fn choices(&self) -> Choices {
        Choices {
            own: self.faction.clone(),
            opponent: self.opponent.clone(),
            level: self.strength.clone(),
            map: self.map.as_ref().map(PathBuf::from),
        }
    }
}

/// The file the settings are kept in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsFile {
    path: PathBuf,
}

impl SettingsFile {
    /// The file of the user who runs this program. Only the client program may ask for it.
    ///
    /// # Errors
    /// [`SettingsError::NoFolder`] when the environment names no folder for settings.
    pub fn of_player() -> Result<Self, SettingsError> {
        let folder = user_folders::config().ok_or(SettingsError::NoFolder)?;
        Ok(Self::within(&folder))
    }

    /// The file in `folder`, which is made when something is first written.
    #[must_use]
    pub fn within(folder: &Path) -> Self {
        Self {
            path: folder.join(FILE_NAME),
        }
    }

    /// Where the file is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What the file remembers. A file that is missing or cannot be read remembers nothing, and a
    /// field that cannot be used is left out; the log says so.
    #[must_use]
    pub fn load(&self) -> Remembered {
        let mut texts = match self.read() {
            Ok(texts) => texts,
            Err(error) => {
                warn!("No settings are remembered: {error}");
                return Remembered::default();
            }
        };
        let mut remembered = Remembered::default();
        for (name, field) in remembered.fields() {
            *field = match texts.remove(name) {
                Some(Value::String(text)) => Some(text),
                Some(_) => {
                    warn!("The remembered {name} is no text and takes its default");
                    None
                }
                None => None,
            };
        }
        remembered.drop_unusable();
        remembered
    }

    /// Writes the fields `used` holds over those of the file and leaves the others, also those of
    /// another build. A damaged file is replaced. Writes nothing when nothing changes.
    ///
    /// # Errors
    /// [`SettingsError`] when the file cannot be read or written. It is as it was then.
    pub fn remember(&self, mut used: Remembered) -> Result<(), SettingsError> {
        let mut texts = match self.read() {
            Err(SettingsError::Damaged(error)) => {
                warn!("The damaged settings are replaced: {error}");
                BTreeMap::new()
            }
            read => read?,
        };
        let before = texts.clone();
        for (name, field) in used.fields() {
            if let Some(text) = field.take() {
                texts.insert(name.to_owned(), Value::String(text));
            }
        }
        if texts == before {
            return Ok(());
        }
        self.write(&ron::ser::to_string_pretty(
            &texts,
            ron::ser::PrettyConfig::default(),
        )?)
    }

    /// The texts of the file by name; none when there is no file.
    fn read(&self) -> Result<BTreeMap<String, Value>, SettingsError> {
        let metadata = match std::fs::metadata(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            metadata => metadata.map_err(|source| self.failed(source))?,
        };
        if !metadata.is_file() || metadata.len() > FILE_LIMIT {
            return Err(SettingsError::NotAFile(self.path.clone()));
        }
        let bytes = std::fs::read(&self.path).map_err(|source| self.failed(source))?;
        Ok(ron::de::from_bytes(&bytes)?)
    }

    /// Puts a file with `text` in place of the settings file, whole or not at all.
    fn write(&self, text: &str) -> Result<(), SettingsError> {
        // A rename would replace a read-only file on some systems and not on others.
        if std::fs::metadata(&self.path).is_ok_and(|found| found.permissions().readonly()) {
            return Err(SettingsError::ReadOnly(self.path.clone()));
        }
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(|source| self.failed(source))?;
        }
        let (part, mut file) = self.create_part()?;
        let written = file.write_all(text.as_bytes());
        // Some systems move no open file.
        drop(file);
        written
            .and_then(|()| std::fs::rename(&part, &self.path))
            .map_err(|source| {
                if let Err(error) = std::fs::remove_file(&part) {
                    warn!("{} is left behind: {error}", user_folders::shown(&part));
                }
                self.failed(source)
            })
    }

    /// Makes the file that is written first, beside the settings file and with a name no other
    /// client uses.
    fn create_part(&self) -> Result<(PathBuf, std::fs::File), SettingsError> {
        let process = std::process::id();
        let mut attempt = 1;
        loop {
            let part = self.path.with_extension(format!("{process}-{attempt}.tmp"));
            match std::fs::File::create_new(&part) {
                Ok(file) => return Ok((part, file)),
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists && attempt < NAME_ATTEMPTS =>
                {
                    attempt += 1;
                }
                Err(source) => return Err(self.failed(source)),
            }
        }
    }

    fn failed(&self, source: io::Error) -> SettingsError {
        SettingsError::Io {
            path: self.path.clone(),
            source,
        }
    }
}

/// What the player's client starts from. The default is a fresh client that remembers nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerStart {
    /// The bubbles' look for this run, before the remembered one.
    pub look: Option<BubbleLook>,
    /// The haze behind moving units for this run, before the remembered one.
    pub haze: Option<UnitHaze>,
    /// Where settings are read from and written to.
    pub file: Option<SettingsFile>,
    /// Where the tickets back into interrupted matches are kept. Without it none is written.
    pub tickets: Option<TicketFolder>,
    /// Whether the game may play sounds, and so open the audio device ([`crate::sound::start`]).
    pub sound: bool,
    /// The graphics systems the renderer may use.
    pub graphics: GraphicsStart,
    /// The file the log goes into, beside the window.
    pub log: Option<LogFile>,
}

impl PlayerStart {
    /// Gives `app`, which has the client's plugins and its sounds and has not run yet, its defaults, and has it
    /// remember what the player uses if there is a file for that.
    pub fn apply(self, app: &mut App) {
        if let Some(tickets) = self.tickets {
            app.insert_resource(tickets);
        }
        let Some(file) = self.file else {
            app.insert_resource(self.look.unwrap_or_default())
                .insert_resource(self.haze.unwrap_or_default());
            return;
        };
        let remembered = file.load();
        info!("Settings are kept in {}", user_folders::shown(file.path()));
        let look = remembered.bubble_look.as_deref();
        let look = self.look.or(look.and_then(|name| name.parse().ok()));
        let haze = remembered.unit_haze.as_deref();
        let haze = self.haze.or(haze.and_then(|name| name.parse().ok()));
        app.insert_resource(look.unwrap_or_default())
            .insert_resource(haze.unwrap_or_default());
        let choices = remembered.choices();
        let volume = remembered.volume.as_deref();
        let volume = volume.and_then(|name| name.parse::<SoundVolume>().ok());
        let world = app.world_mut();
        if let (Some(volume), Some(mut used)) = (volume, world.get_resource_mut::<SoundVolume>()) {
            *used = volume;
        }
        world
            .resource_mut::<SkirmishSetup>()
            .choices
            .clone_from(&choices);
        let screens = world.resource_mut::<NetScreens>().into_inner();
        screens.pane = remembered
            .page
            .as_deref()
            .and_then(Pane::named)
            .unwrap_or_default();
        let entry = &mut screens.entry;
        for (field, text) in [
            (&mut entry.name, remembered.name),
            (&mut entry.port, remembered.port),
            (&mut entry.address, remembered.address),
        ] {
            if let Some(text) = text {
                *field = text;
            }
        }
        app.insert_resource(Keeper {
            file,
            unchecked: Some(choices),
        })
        .add_systems(
            Update,
            (
                report_unoffered
                    .after(open_setup)
                    .in_set(BattleSet::CommitSession),
                remember_used
                    .after(skirmish_setup_screen)
                    .after(match_menu_system)
                    .in_set(BattleSet::CollectIntent),
            ),
        );
    }
}

/// The settings file of a running client.
#[derive(Resource, Debug)]
struct Keeper {
    file: SettingsFile,
    /// The remembered picks, until the setup screen has opened with them.
    unchecked: Option<Choices>,
}

/// Logs which remembered picks the setup screen replaced, when it first opens.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn report_unoffered(mut keeper: ResMut<'_, Keeper>, setup: Res<'_, SkirmishSetup>) {
    if setup.phase() != SetupPhase::Open || keeper.unchecked.is_none() {
        return;
    }
    let Some(wanted) = keeper.unchecked.take() else {
        return;
    };
    let taken = &setup.choices;
    let path = |map: &Option<PathBuf>| map.as_ref().map(|map| map.display().to_string());
    for (what, wanted, taken) in [
        ("faction", wanted.own, taken.own.clone()),
        ("opponent", wanted.opponent, taken.opponent.clone()),
        ("strength", wanted.level, taken.level.clone()),
        ("map", path(&wanted.map), path(&taken.map)),
    ] {
        if wanted.is_some() && wanted != taken {
            warn!("The remembered {what} {wanted:?} is not offered; {taken:?} is picked");
        }
    }
}

/// What tells that a value was used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Uses {
    /// The side of a network match that is on.
    role: Option<Role>,
    /// Whether a match loads from the setup screen.
    starting: bool,
    look: BubbleLook,
    haze: UnitHaze,
    volume: Option<SoundVolume>,
}

/// Writes down what the player has just used: the picks of a match against the computer that
/// starts, what a match is hosted or joined with, and the look, haze and volume chosen in the match menu.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn remember_used(
    mut last: Local<'_, Option<Uses>>,
    keeper: Res<'_, Keeper>,
    setup: Res<'_, SkirmishSetup>,
    net: Res<'_, NetScreens>,
    look: Res<'_, BubbleLook>,
    haze: Res<'_, UnitHaze>,
    volume: Option<Res<'_, SoundVolume>>,
) {
    let now = Uses {
        role: net.role(),
        starting: setup.phase() == SetupPhase::Starting,
        look: *look,
        haze: *haze,
        volume: volume.map(|volume| *volume),
    };
    // The first frame shows what this run started with, which nobody chose.
    let before = last.replace(now).unwrap_or(now);
    if now == before {
        return;
    }
    let mut used = used_since(before, now, &setup.choices, &net);
    if now.look != before.look {
        used.bubble_look = Some(now.look.name().to_owned());
    }
    if now.haze != before.haze {
        used.unit_haze = Some(now.haze.name().to_owned());
    }
    if now.volume != before.volume {
        used.volume = now.volume.map(|volume| volume.name().to_owned());
    }
    if let Err(error) = keeper.file.remember(used) {
        warn!("The settings are not remembered: {error}");
    }
}

/// The picks and texts that were used between two frames.
fn used_since(before: Uses, now: Uses, choices: &Choices, net: &NetScreens) -> Remembered {
    let typed = |text: &str| Some(text.trim().to_owned());
    let map = || Some(choices.map.as_ref()?.to_str()?.to_owned());
    let page = |pane: Pane| Some(pane.name().to_owned());
    match now.role {
        Some(Role::Host) if now.role != before.role => Remembered {
            name: typed(&net.entry.name),
            page: page(Pane::Host),
            port: typed(&net.entry.port),
            faction: choices.own.clone(),
            map: map(),
            ..Remembered::default()
        },
        Some(Role::Guest) if now.role != before.role => Remembered {
            name: typed(&net.entry.name),
            page: page(Pane::Join),
            address: typed(&net.entry.address),
            faction: choices.own.clone(),
            ..Remembered::default()
        },
        None if now.starting && !before.starting => Remembered {
            faction: choices.own.clone(),
            opponent: choices.opponent.clone(),
            strength: choices.level.clone(),
            page: page(Pane::Computer),
            map: map(),
            ..Remembered::default()
        },
        _ => Remembered::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn everything() -> Remembered {
        let mut all = Remembered {
            name: Some("Zoë \"Z\" \\ 李".into()),
            port: Some("7300".into()),
            address: Some("bens-pc.local:99".into()),
            bubble_look: Some("tinted".into()),
            page: Some("join".into()),
            unit_haze: Some("dust".into()),
            volume: Some("30".into()),
            ..Remembered::default()
        };
        for (name, field) in all.fields() {
            field.get_or_insert_with(|| format!("some {name}"));
        }
        all
    }

    /// The names of the files in `folder`.
    fn files(folder: &Path) -> io::Result<Vec<String>> {
        std::fs::read_dir(folder)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }

    #[test]
    fn what_is_remembered_is_read_again_and_leaves_one_file() -> TestResult {
        let root = tempfile::tempdir()?;
        // The folder is not there on a fresh installation.
        let folder = root.path().join("deep/down");
        let file = SettingsFile::within(&folder);
        assert_eq!(file.load(), Remembered::default());
        file.remember(everything())?;
        file.remember(everything())?;
        assert_eq!(file.load(), everything());
        assert_eq!(files(&folder)?, [FILE_NAME]);
        Ok(())
    }

    #[test]
    fn two_clients_keep_each_others_fields_and_those_of_another_build() -> TestResult {
        let root = tempfile::tempdir()?;
        let [host, guest] = [(), ()].map(|()| SettingsFile::within(root.path()));
        std::fs::write(host.path(), r#"{"later": (1, "x"), "port": "7251"}"#)?;
        let _ = (host.load(), guest.load());
        host.remember(Remembered {
            name: Some("Ann".into()),
            port: Some("7300".into()),
            ..Remembered::default()
        })?;
        guest.remember(Remembered {
            name: Some("Ben".into()),
            address: Some("127.0.0.1".into()),
            ..Remembered::default()
        })?;
        assert_eq!(
            host.load(),
            Remembered {
                name: Some("Ben".into()),
                port: Some("7300".into()),
                address: Some("127.0.0.1".into()),
                ..Remembered::default()
            }
        );
        assert!(std::fs::read_to_string(host.path())?.contains("later"));
        Ok(())
    }

    #[test]
    fn clients_that_write_at_once_never_leave_half_a_file() -> TestResult {
        let root = tempfile::tempdir()?;
        let file = SettingsFile::within(root.path());
        file.remember(everything())?;
        std::thread::scope(|scope| {
            let clients: Vec<_> = ["1", "2", "3"]
                .into_iter()
                .map(|client| {
                    let file = &file;
                    scope.spawn(move || {
                        (1..=50).try_for_each(|round| {
                            let used = Remembered {
                                port: Some(format!("{client}{round}")),
                                ..Remembered::default()
                            };
                            file.remember(used)?;
                            // A half-written file would hold no name.
                            assert_eq!(file.load().name, everything().name);
                            Ok::<(), SettingsError>(())
                        })
                    })
                })
                .collect();
            for client in clients {
                client.join().map_err(|_| "a client failed")??;
            }
            Ok::<(), Box<dyn std::error::Error>>(())
        })?;
        assert_eq!(files(root.path())?, [FILE_NAME]);
        Ok(())
    }

    #[test]
    fn a_damaged_file_remembers_nothing_and_is_replaced() -> TestResult {
        let root = tempfile::tempdir()?;
        let file = SettingsFile::within(root.path());
        file.remember(everything())?;
        let whole = std::fs::read(file.path())?;
        let half = &whole[..whole.len() / 2];
        for content in [&b""[..], half, b"\xff\xfe\0", b"[1, 2]", &[b'['; 9_000]] {
            std::fs::write(file.path(), content)?;
            assert_eq!(file.load(), Remembered::default());
            file.remember(everything())?;
            assert_eq!(file.load(), everything());
        }
        Ok(())
    }

    #[test]
    fn a_field_that_cannot_be_used_takes_its_default_alone() -> TestResult {
        let root = tempfile::tempdir()?;
        let file = SettingsFile::within(root.path());
        for (name, bad) in [
            ("name", r#""a\nb""#),
            ("name", r#""""#),
            ("port", r#""0""#),
            ("port", "7250"),
            ("address", r#""http://a""#),
            ("bubble_look", r#""wood""#),
            ("page", r#""lobby""#),
            ("unit_haze", r#""Dust""#),
            ("unit_haze", "2"),
            ("volume", r#""70 %""#),
            ("map", "None"),
        ] {
            let mut texts = Vec::new();
            let mut expected = everything();
            for (other, field) in expected.fields() {
                let text = if other == name {
                    *field = None;
                    bad.to_owned()
                } else {
                    ron::to_string(field.as_deref().unwrap_or_default())?
                };
                texts.push(format!("{other:?}: {text}"));
            }
            let texts = format!("{{{}}}", texts.join(", "));
            std::fs::write(file.path(), &texts)?;
            assert_eq!(file.load(), expected, "{texts}");
        }
        Ok(())
    }

    #[test]
    fn what_cannot_be_written_stays_as_it_is() -> TestResult {
        let root = tempfile::tempdir()?;
        let file = SettingsFile::within(root.path());
        file.remember(everything())?;
        let whole = std::fs::read(file.path())?;
        let mut permissions = std::fs::metadata(file.path())?.permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(file.path(), permissions)?;
        let other = Remembered {
            name: Some("Ben".into()),
            ..Remembered::default()
        };
        let refused = file.remember(other.clone());
        assert!(matches!(refused, Err(SettingsError::ReadOnly(_))));
        assert_eq!(std::fs::read(file.path())?, whole);
        assert_eq!(file.load(), everything());
        assert_eq!(files(root.path())?, [FILE_NAME]);

        // A directory in the file's place, a file in the folder's place, and a huge file.
        let folder = root.path().join("folder");
        let blocked = SettingsFile::within(&folder);
        std::fs::create_dir_all(blocked.path())?;
        assert_eq!(blocked.load(), Remembered::default());
        assert!(blocked.remember(other.clone()).is_err());
        let blocked = SettingsFile::within(file.path());
        assert_eq!(blocked.load(), Remembered::default());
        assert!(blocked.remember(other.clone()).is_err());
        let huge = SettingsFile::within(&root.path().join("huge"));
        huge.remember(other.clone())?;
        std::fs::File::options()
            .write(true)
            .open(huge.path())?
            .set_len(FILE_LIMIT + 1)?;
        assert_eq!(huge.load(), Remembered::default());
        assert!(huge.remember(other).is_err());
        Ok(())
    }
}
