//! One frame of an identity's admitted atlas, for a screen that shows it with no battle on.
//!
//! # Responsibility
//! [`StillRead`] reads the GPU file of an identity's own atlas and keeps the first frame it idles
//! in as a flat image, which egui can draw. It makes nothing resident and touches no registry: the
//! working set ([`super::residency`]) stays what the battle needs.
//!
//! # Invariants
//! - The picture is the admitted atlas's own frame, trimmed as the file is.
//! - An identity without a GPU file has no such picture.

use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::TextureViewDescriptor;
use sim_types::{AnimState, UnitTypeId};

use super::residency::AtlasRead;
use super::{AtlasKind, ClientMediaError, ClientMediaStatus};
use crate::bubble_shader::{frame_index_at, FlipbookRegistry};

/// The still of one identity, to be read on any thread.
pub struct StillRead {
    unit_type: UnitTypeId,
    atlas: AtlasRead,
    layer: usize,
}

impl ClientMediaStatus {
    /// What is needed to read the still of `unit_type`; `None` if no GPU file of it was admitted.
    #[must_use]
    pub fn still_read(
        &self,
        unit_type: UnitTypeId,
        registry: &FlipbookRegistry,
    ) -> Option<StillRead> {
        // The first upload is the identity's own atlas; the others are its modes'.
        let (key, _) = self.entries.get(&unit_type)?.uploads.first()?;
        if key.0 != AtlasKind::Ktx2 {
            return None;
        }
        let layer = frame_index_at(registry.get_meta(unit_type), AnimState::Idle, 0.0);
        Some(StillRead {
            unit_type,
            atlas: self.residency.read_job(key, "still", 0)?,
            layer: usize::try_from(layer).ok()?,
        })
    }
}

impl StillRead {
    /// Reads the file and returns the identity with its still, whose size is that of the part of the
    /// frame the file holds.
    ///
    /// # Errors
    /// The file's failure, as when the atlas is made resident.
    pub fn read(self) -> Result<(UnitTypeId, Image), ClientMediaError> {
        let mut still = self.atlas.read()?.array;
        let size = &mut still.texture_descriptor.size;
        let layers = size.depth_or_array_layers.max(1) as usize;
        let bytes = still.data.len() / layers;
        size.depth_or_array_layers = 1;
        // Without a renderer an atlas has no bytes to begin with.
        still.data = still.data.split_off(self.layer.min(layers - 1) * bytes);
        still.data.truncate(bytes);
        // `bevy_egui` looks its images up in the main world.
        still.asset_usage = RenderAssetUsages::default();
        still.texture_view_descriptor = Some(TextureViewDescriptor::default());
        Ok((self.unit_type, still))
    }
}
