//! The pictures of the factions a player picks from.
//!
//! # Responsibility
//! [`FactionFaces`] holds a still of each offered faction's town hall, which [`load_faces`] reads on
//! a thread of its own when the setup screen opens. No atlas is resident then, so they are images of
//! their own ([`StillRead`]).
//!
//! # Invariants
//! - A hall whose still is not there yet, or cannot be read, has no face: the screen then shows the
//!   faction's name alone.
//! - Each is read once in a client's life.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Mutex, PoisonError};

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use sim_types::UnitTypeId;

use super::SkirmishSetup;
use crate::battle_hud::forms::Face;
use crate::bubble_shader::FlipbookRegistry;
use crate::hud_pictures::Picture;
use crate::media::still::StillRead;
use crate::media::ClientMediaStatus;

/// The stills of the offered factions' town halls.
#[derive(Resource, Default)]
pub struct FactionFaces {
    faces: BTreeMap<UnitTypeId, (Handle<Image>, Face)>,
    /// The halls asked for so far.
    asked: Vec<UnitTypeId>,
    arriving: Option<Mutex<Receiver<(UnitTypeId, Image)>>>,
}

impl FactionFaces {
    /// The still of the town hall `hall`, if it is there.
    #[must_use]
    pub fn of(&self, hall: Option<UnitTypeId>) -> Option<Face> {
        self.faces.get(&hall?).map(|(_, face)| *face)
    }

    fn start(&mut self, reads: Vec<StillRead>) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let reading = move || {
            for still in reads {
                match still.read() {
                    Ok(still) => {
                        // Without a receiver the client is closing.
                        let _ = sender.send(still);
                    }
                    Err(error) => warn!("A faction is shown without its picture: {error}"),
                }
            }
        };
        let thread = std::thread::Builder::new()
            .name("faction faces".into())
            .spawn(reading);
        match thread {
            Ok(_) => self.arriving = Some(Mutex::new(receiver)),
            Err(error) => warn!("The factions are shown without their pictures: {error}"),
        }
    }
}

/// Asks for the stills of the offered factions while the setup screen is open, and takes up those
/// that arrive.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn load_faces(
    mut contexts: EguiContexts<'_, '_>,
    setup: Res<'_, SkirmishSetup>,
    media: Option<Res<'_, ClientMediaStatus>>,
    registry: Option<Res<'_, FlipbookRegistry>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut faces: ResMut<'_, FactionFaces>,
) {
    let faces = &mut *faces;
    while let Some(arriving) = &mut faces.arriving {
        let arriving = arriving.get_mut().unwrap_or_else(PoisonError::into_inner);
        let (hall, still) = match arriving.try_recv() {
            Ok(arrived) => arrived,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                faces.arriving = None;
                break;
            }
        };
        let size = still.size_f32();
        let image = images.add(still);
        let picture = Picture {
            texture: contexts.add_image(image.clone()),
            uv: egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        };
        let size = egui::vec2(size.x, size.y);
        faces.faces.insert(hall, (image, Face { picture, size }));
    }
    let (Some(media), Some(registry)) = (media, registry) else {
        return;
    };
    let halls = setup.content.factions.iter().filter_map(|it| it.hall);
    let mut reads = Vec::new();
    for hall in halls {
        if !faces.asked.contains(&hall) {
            faces.asked.push(hall);
            reads.extend(media.still_read(hall, &registry));
        }
    }
    if !reads.is_empty() {
        faces.start(reads);
    }
}
