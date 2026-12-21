//! The five layers of the clean-room pipeline as named stubs (plan
//! `2026-12-20-cleanroom-movement` §2.1, WP-C2).
//!
//! # Responsibility
//! Names each layer ([`CleanroomLayer`]) with the work package that builds it, and runs it.
//! Until a layer is built, running it is an error ([`CleanroomError::LayerNotBuilt`]): a world
//! that selects `MovementPipeline::Cleanroom` before WP-C5 gets a movement diagnostic every
//! tick and no unit moves. There is no silent no-op and no fallback to another pipeline
//! (charter §1.2). Each work package that builds a layer replaces its arm here with a call into
//! the layer's own module (`route.rs`, `intent.rs`, `steer.rs`, `contact.rs`, `clamp.rs`,
//! plan §2.3).
//!
//! # Invariants
//! - [`run`] never returns `Ok` for a layer that is not built.

use super::CleanroomError;
use std::fmt;

/// One layer of the clean-room design (CR-§3), in the order the tick runs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CleanroomLayer {
    /// Layer 2, intent: mode, goal point, want-speed, target choice, melee places (CR-§3.2).
    Intent,
    /// Layer 1, route: direction and remaining distance from the cost-to-go fields (CR-§3.1).
    Route,
    /// Layer 3, steer: velocity from the blocked arcs and the commitment rule (CR-§3.3).
    Steer,
    /// Layer 4, contact: the pair passes by mobility (CR-§3.4).
    Contact,
    /// Layer 5, terrain clamp and the pinned pass (CR-§3.5).
    Clamp,
}

impl CleanroomLayer {
    /// Every layer, in tick order: intent decides the goal the route is asked for, steering
    /// follows the route, then contact and the clamp after every unit moved.
    pub const ALL: [Self; 5] = [
        Self::Intent,
        Self::Route,
        Self::Steer,
        Self::Contact,
        Self::Clamp,
    ];

    /// The work package of plan `2026-12-20-cleanroom-movement` §7 that builds this layer.
    #[must_use]
    pub const fn work_package(self) -> &'static str {
        match self {
            Self::Intent => "WP-C7",
            Self::Route => "WP-C4",
            Self::Steer | Self::Contact | Self::Clamp => "WP-C5",
        }
    }

    /// The layer's name in CR-§3.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Intent => "intent",
            Self::Route => "route",
            Self::Steer => "steer",
            Self::Contact => "contact",
            Self::Clamp => "clamp",
        }
    }
}

impl fmt::Display for CleanroomLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Runs `layer` for this tick.
///
/// # Errors
/// [`CleanroomError::LayerNotBuilt`] for every layer: none is built before WP-C5.
pub fn run(layer: CleanroomLayer) -> Result<(), CleanroomError> {
    Err(CleanroomError::LayerNotBuilt {
        layer,
        work_package: layer.work_package(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layer_is_an_error_until_built() {
        for layer in CleanroomLayer::ALL {
            assert_eq!(
                run(layer),
                Err(CleanroomError::LayerNotBuilt {
                    layer,
                    work_package: layer.work_package(),
                }),
                "{layer}"
            );
        }
    }

    #[test]
    fn the_layers_run_in_the_order_of_the_design() {
        let mut sorted = CleanroomLayer::ALL;
        sorted.sort_unstable();
        assert_eq!(sorted, CleanroomLayer::ALL);
        assert_eq!(CleanroomLayer::Route.to_string(), "route");
    }
}
