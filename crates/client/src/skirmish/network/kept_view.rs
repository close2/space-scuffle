//! The control groups, the camera and its saved places of a match over a network, for a game that is closed in the
//! middle of it.
//!
//! # Responsibility
//! [`keep_view`] writes them to a small file beside the ticket back into the match
//! ([`super::ticket`]), and gives them back once the player is in the match again. They stay on this
//! computer: neither the other player nor the simulation hears of them.
//!
//! # The life of a file
//! ```text
//! match runs            looked at once a second, and written on a thread of its own if it changed
//! way back              read while the past is run again, and given back on the first frame of play
//! the ticket goes       it goes too (`ticket::remove`)
//! ```
//!
//! # The file
//! It has the ticket's name with another ending. A magic number and a format version, then: the camera's
//! ground target and distance in world units, each control group as a count and the entity IDs, for each
//! key of a saved place whether it has one and that place's target and distance, and
//! a digest of all that, which starts from the match's key. Both games run the same simulation, so
//! an entity has the same ID when the past has been run again.
//!
//! # Invariants
//! - A file that is missing, damaged, too large, of another version or of another match gives nothing back, and no
//!   content of one panics.
//! - No failure here is shown to the player or stops anything. The log has one line of it.
//! - A frame on which nothing has changed allocates nothing and touches no file.

use std::fs::File;
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use bevy::prelude::*;
use lockstep::MatchKey;
use sim_types::{EntityId, PlayerSlot};
use xxhash_rust::xxh64::xxh64;

use super::link::SessionLink;
use super::ticket::{create_private, take, PART_EXTENSION};
use crate::battle_pipeline::session::BattleSession;
use crate::battle_selection::BattleSelection;
use crate::camera::{RtsCamera, MIN_CAMERA_DISTANCE};
use crate::input_bindings::{CAMERA_BOOKMARK_KEYS, CONTROL_GROUP_COUNT};
use crate::net_match::NetMatch;

/// What a file starts with: the magic number and the version of the layout above.
const HEAD: &[u8; 9] = b"SSGROUPS\x02";

/// The ending of a file's name.
const EXTENSION: &str = "groups";

/// Most members of one control group that are kept. No player has as many units.
const MEMBERS_LIMIT: usize = 1500;

/// Most bytes of a file that are read: more than full groups make.
const FILE_LIMIT: u64 = 1 << 16;

/// Least time between two writes.
const INTERVAL: Duration = Duration::from_secs(1);

/// The file beside the ticket at `ticket`.
pub(super) fn beside(ticket: &Path) -> PathBuf {
    ticket.with_extension(EXTENSION)
}

/// Whether the file at `path` is one of this module whose ticket is gone.
pub(super) fn is_left_over(path: &Path) -> bool {
    let is_ours = path.extension().is_some_and(|it| it == EXTENSION);
    is_ours && !path.with_extension(super::ticket::EXTENSION).exists()
}

/// Ground target and distance of a camera, in world units.
type View = (Vec2, f32);

/// What a player gets back.
#[derive(Debug, Default, PartialEq)]
struct KeptView {
    camera: View,
    groups: [Vec<EntityId>; CONTROL_GROUP_COUNT],
    /// The saved place of each of [`CAMERA_BOOKMARK_KEYS`].
    places: [Option<View>; CAMERA_BOOKMARK_KEYS.len()],
}

fn write_view((target, distance): View, bytes: &mut Vec<u8>) {
    for number in [target.x, target.y, distance] {
        bytes.extend_from_slice(&number.to_le_bytes());
    }
}

/// Takes from `rest` what [`write_view`] has written, unless a number is not finite.
fn take_view(rest: &mut &[u8]) -> Option<View> {
    let mut number = || {
        let number = f32::from_le_bytes(take(rest)?);
        number.is_finite().then_some(number)
    };
    Some((Vec2::new(number()?, number()?), number()?))
}

/// Writes the content of a file of the match of `key` into `bytes`, in place of what is there.
fn encode(selection: &BattleSelection, camera: &RtsCamera, key: MatchKey, bytes: &mut Vec<u8>) {
    bytes.clear();
    bytes.extend_from_slice(HEAD);
    write_view((camera.target, camera.distance), bytes);
    for index in 0..CONTROL_GROUP_COUNT {
        let group = selection.group(index);
        let group = group.get(..MEMBERS_LIMIT).unwrap_or(group);
        bytes.extend_from_slice(&u16::try_from(group.len()).unwrap_or(u16::MAX).to_le_bytes());
        for id in group {
            bytes.extend_from_slice(&id.0.to_le_bytes());
        }
    }
    for key in &CAMERA_BOOKMARK_KEYS {
        let place = camera.bookmarks.get(key);
        bytes.push(u8::from(place.is_some()));
        if let Some(&place) = place {
            write_view(place, bytes);
        }
    }
    let digest = digest(bytes, key);
    bytes.extend_from_slice(&digest.to_le_bytes());
}

/// The digest at the end of a file, which no other match gives to the same `body`.
fn digest(body: &[u8], key: MatchKey) -> u64 {
    xxh64(body, xxh64(&key.to_bytes(), 0))
}

impl KeptView {
    /// What a file with this content holds, or `None` if it is no undamaged one of the match of
    /// `key`.
    fn decode(bytes: &[u8], key: MatchKey) -> Option<Self> {
        let (body, written) = bytes.split_last_chunk()?;
        if digest(body, key) != u64::from_le_bytes(*written) {
            return None;
        }
        let mut rest = body.strip_prefix(HEAD)?;
        let mut view = Self {
            camera: take_view(&mut rest)?,
            ..Self::default()
        };
        for group in &mut view.groups {
            for _ in 0..u16::from_le_bytes(take(&mut rest)?) {
                group.push(EntityId(u32::from_le_bytes(take(&mut rest)?)));
            }
        }
        for place in &mut view.places {
            *place = match take(&mut rest)? {
                [0] => None,
                [1] => Some(take_view(&mut rest)?),
                _ => return None,
            };
        }
        rest.is_empty().then_some(view)
    }

    /// Reads the file beside `ticket`, whose match has `key`.
    fn read(ticket: &Path, key: MatchKey) -> Option<Self> {
        let path = beside(ticket);
        // Opening what is no file could block.
        if !std::fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        // One byte more than allowed, so that a longer file is not mistaken for a whole one.
        let mut file = File::open(&path).ok()?.take(FILE_LIMIT + 1);
        let length = file.read_to_end(&mut bytes).ok()?;
        let view = (length as u64 <= FILE_LIMIT)
            .then(|| Self::decode(&bytes, key))
            .flatten();
        if view.is_none() {
            info!("The control groups of the closed game cannot be read");
        }
        view
    }

    /// Points `camera` where it was and gives it its saved places. A distance no player can zoom to is brought into bounds, as
    /// the camera's own system does with a target outside the map.
    fn point(&self, camera: &mut RtsCamera) {
        let farthest = camera.max_distance.max(MIN_CAMERA_DISTANCE);
        let bound = |(target, distance): View| {
            let distance = distance.clamp(MIN_CAMERA_DISTANCE, farthest);
            (target, distance)
        };
        (camera.target, camera.distance) = bound(self.camera);
        camera.framed = None;
        for (key, place) in CAMERA_BOOKMARK_KEYS.into_iter().zip(self.places) {
            if let Some(place) = place {
                camera.bookmarks.insert(key, bound(place));
            }
        }
    }
}

/// Puts `bytes` into the file beside `ticket`, which appears whole or not at all.
fn write(ticket: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = ticket.with_extension(PART_EXTENSION);
    let path = beside(ticket);
    // A game that crashed at this point has left one.
    remove(&part)?;
    let written = create_private(&part).and_then(|mut file| {
        file.write_all(bytes)?;
        // Else a computer that fails could have the name without the content.
        file.sync_all()?;
        std::fs::rename(&part, &path)
    });
    if let Err(error) = written {
        // The first failure is the one to tell.
        let _ = remove(&part);
        return Err(error);
    }
    // The ticket is removed before its companion. If that came before the renaming, nobody else
    // removes this file.
    if ticket.exists() {
        Ok(())
    } else {
        remove(&path)
    }
}

/// Removes the file at `path`. One that is gone already is no failure.
fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Keeps the file beside the ticket of one match up to date.
#[derive(Debug, Default)]
pub(in crate::skirmish) struct ViewKeeper {
    /// The ticket's file. Empty while there is none.
    ticket: PathBuf,
    /// What the player gets back once they are in the match again.
    pending: Option<KeptView>,
    /// What the file holds, or is about to.
    written: Vec<u8>,
    /// What it should hold, kept for its storage.
    current: Vec<u8>,
    since_look: Duration,
    writer: Option<JoinHandle<io::Result<()>>>,
    /// Whether the log says that a file could not be written.
    has_warned: bool,
}

impl ViewKeeper {
    /// Follows the match to the ticket at `ticket`. On the way back into it (`is_returning`), its
    /// file is read.
    fn follow(&mut self, ticket: &Path, key: MatchKey, is_returning: bool) {
        if self.ticket == ticket {
            return;
        }
        if self.ticket.as_os_str().is_empty() && is_returning {
            self.pending = KeptView::read(ticket, key);
        }
        // A renewed ticket has no file beside it yet.
        ticket.clone_into(&mut self.ticket);
        self.written.clear();
        self.since_look = INTERVAL;
    }

    /// Looks for a change, if a frame that took `elapsed` makes it time to, and has it written.
    fn look(
        &mut self,
        selection: &BattleSelection,
        camera: &RtsCamera,
        key: MatchKey,
        elapsed: Duration,
    ) {
        self.since_look = self.since_look.saturating_add(elapsed);
        if self.since_look < INTERVAL || !self.is_writer_done() {
            return;
        }
        self.since_look = Duration::ZERO;
        encode(selection, camera, key, &mut self.current);
        if self.current == self.written {
            return;
        }
        std::mem::swap(&mut self.current, &mut self.written);
        let (ticket, bytes) = (self.ticket.clone(), self.written.clone());
        let writer = std::thread::Builder::new().name("kept view".into());
        match writer.spawn(move || write(&ticket, &bytes)) {
            Ok(writer) => self.writer = Some(writer),
            Err(error) => self.note_failure(&error),
        }
    }

    /// Whether no write is on its way. Notes how the last one ended.
    fn is_writer_done(&mut self) -> bool {
        if self.writer.as_ref().is_some_and(|it| !it.is_finished()) {
            return false;
        }
        if let Some(Ok(Err(error))) = self.writer.take().map(JoinHandle::join) {
            self.note_failure(&error);
        }
        true
    }

    /// Has the file written again at the next look.
    fn note_failure(&mut self, error: &io::Error) {
        self.written.clear();
        if !self.has_warned {
            self.has_warned = true;
            warn!("After a crash the control groups may be lost: {error}");
        }
    }
}

/// Keeps the control groups, the camera and its saved places of a match that has a ticket, and gives them back to a
/// player who has come back into it. Runs once the frame's snapshot is presented, so that a unit
/// that has died meanwhile is left out.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(in crate::skirmish) fn keep_view(
    mut keeper: Local<'_, ViewKeeper>,
    link: Res<'_, SessionLink>,
    net: Option<Res<'_, NetMatch>>,
    battle: Res<'_, BattleSession>,
    mut selection: ResMut<'_, BattleSelection>,
    mut cameras: Query<'_, '_, &mut RtsCamera>,
    time: Res<'_, Time<Real>>,
) {
    let Some(ticket) = link.ticket_path() else {
        if !keeper.ticket.as_os_str().is_empty() {
            *keeper = ViewKeeper::default();
        }
        return;
    };
    let Some((net, key)) = net.as_ref().and_then(|net| Some((net, net.match_key()?))) else {
        return;
    };
    keeper.follow(ticket, key, net.is_returning());
    let owner = net.local_slot().map(PlayerSlot::id);
    if net.is_returning()
        || !battle.is_ready()
        || !selection.is_of(battle.commands.generation(), owner)
    {
        return;
    }
    let Ok(mut camera) = cameras.get_single_mut() else {
        return;
    };
    if let Some(view) = keeper.pending.take() {
        view.point(&mut camera);
        selection.restore_groups(view.groups, &battle.frames.presented().bubbles);
    }
    keeper.look(&selection, &camera, key, time.delta());
}

#[cfg(test)]
mod tests;
