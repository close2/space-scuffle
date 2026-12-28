//! Production lines a module adds to the structure it touches.
//!
//! `StarCraft` II 5.0.14's Reactor is attached to one building and lets it train two units at a
//! time. Our module stands free, so nearness takes the place of the attachment, as a power field
//! does for power.
//!
//! # Rules
//! - **Touching.** Two footprints touch when an edge of one meets an edge of the other over at
//!   least one cell. Footprints that meet only at a corner do not touch.
//! - **One to one.** A module serves one structure and a structure is served by one module. The
//!   pair is made when the module's foundation is laid, or on the first tick on which a module
//!   without a partner touches a free structure; modules choose in `EntityId` order, each the
//!   free structure with the lowest `EntityId`. A pair stays until one of the two is gone, so a
//!   later building never takes a module away from the structure that uses it.
//! - **At work.** The lines count while both are completed. A pair may be made with a foundation,
//!   which holds the place but adds nothing yet.
//! - **Placement.** A module may only be placed where it would get a partner at once
//!   ([`SimWorld::free_partner`]): anywhere else it would be paid for and do nothing.
//!
//! # How it fits
//! [`SimWorld::update_extra_lines`] runs before the commands of every tick, on the state the
//! previous tick left, as the power phase does; `lifecycle` reads the lines. The partner is hashed
//! (`Entity::serves`) because it depends on the order in which buildings came; the list of lines
//! is derived from it on every tick and is not.

use crate::economy::Footprint;
use crate::{Entity, SimWorld};
use sim_types::{EntityId, ExtraLinesSpec, ModuleLinkView, PlayerId, UnitTypeId};

/// The module pairs of this tick; scratch, rebuilt by every [`SimWorld::update_extra_lines`].
#[derive(Debug, Default)]
pub(crate) struct ExtraLines {
    /// Every living module and the structure it serves, in `EntityId` order.
    links: Vec<(EntityId, Option<EntityId>)>,
    /// Every completed structure a completed module serves, sorted, with the lines it gains.
    at_work: Vec<(EntityId, u8)>,
}

impl ExtraLines {
    /// Units `structure` trains at the same time: 1, and what its module adds.
    pub fn lines_of(&self, structure: EntityId) -> usize {
        let added = self
            .at_work
            .binary_search_by_key(&structure, |(served, _)| *served)
            .ok()
            .and_then(|index| self.at_work.get(index))
            .map_or(0, |(_, lines)| usize::from(*lines));
        1 + added
    }
}

impl SimWorld {
    /// Keeps every module's partner while the pair stands, finds one for each module without, and
    /// lists the structures whose module is at work (module docs).
    pub(crate) fn update_extra_lines(&mut self) {
        let mut scratch = std::mem::take(&mut self.production.self_driven.extra_lines);
        let ExtraLines { links, at_work } = &mut scratch;
        links.clear();
        at_work.clear();
        for module in self.entities.values().filter(|module| module.is_alive()) {
            let Some(spec) = self.extra_lines_spec(module.unit_type_id) else {
                continue;
            };
            let partner = module.serves.filter(|&partner| {
                self.site_of_structure(module.id).is_some_and(|site| {
                    self.can_serve(module.owner, spec, partner)
                        && self.touched_structures(site).any(|id| id == partner)
                })
            });
            links.push((module.id, partner));
        }
        for index in 0..links.len() {
            let (id, None) = links[index] else {
                continue;
            };
            let partner = self.entities.get(&id).and_then(|module| {
                let spec = self.extra_lines_spec(module.unit_type_id)?;
                let site = self.site_of_structure(id)?;
                self.free_partner(module.owner, spec, site, |structure| {
                    links.iter().any(|(_, taken)| *taken == Some(structure))
                })
            });
            links[index].1 = partner;
        }
        for &(id, partner) in &*links {
            if let Some(module) = self.entities.get_mut(&id) {
                module.serves = partner;
            }
            at_work.extend(self.line_added_by(id));
        }
        at_work.sort_unstable();
        self.production.self_driven.extra_lines = scratch;
    }

    /// The structure `module` serves and the lines it adds, when both are completed.
    fn line_added_by(&self, module: EntityId) -> Option<(EntityId, u8)> {
        let module = self.entities.get(&module)?;
        let partner = self.entities.get(&module.serves?)?;
        let spec = self.extra_lines_spec(module.unit_type_id)?;
        (module.is_completed && partner.is_completed).then_some((partner.id, spec.lines))
    }

    /// What a structure of type `module` adds to the one it serves, if it is a module.
    fn extra_lines_spec(&self, module: UnitTypeId) -> Option<&ExtraLinesSpec> {
        let archetype = self.catalog.get(module).ok()?;
        archetype.capabilities.extra_lines.as_ref()
    }

    /// The footprint of the standing structure or foundation `id`.
    fn site_of_structure(&self, id: EntityId) -> Option<Footprint> {
        self.map.structures().get(&id).map(Footprint::of_structure)
    }

    /// The structures standing on the cells that share an edge with `site`, one entry a cell.
    fn touched_structures(&self, site: Footprint) -> impl Iterator<Item = EntityId> + '_ {
        let (right, top) = (site.left + site.width, site.bottom + site.height);
        let above_and_below = (site.left..right)
            .flat_map(move |x| [(Some(x), site.bottom.checked_sub(1)), (Some(x), Some(top))]);
        let beside = (site.bottom..top)
            .flat_map(move |y| [(site.left.checked_sub(1), Some(y)), (Some(right), Some(y))]);
        above_and_below
            .chain(beside)
            .filter_map(|(x, y)| self.map.cell(x?, y?).ok()?.occupying_structure)
    }

    /// Whether `structure` is a living one of `owner`'s, finished or not, that `spec` serves.
    fn can_serve(&self, owner: PlayerId, spec: &ExtraLinesSpec, structure: EntityId) -> bool {
        self.entities.get(&structure).is_some_and(|entity| {
            entity.owner == owner
                && entity.is_alive()
                && self
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|archetype| spec.serves.contains(&archetype.slug))
        })
    }

    /// The structure of `owner` a module with `spec` on `site` would serve: of those it touches
    /// and may serve, the lowest `EntityId` that `taken` does not hold for another module.
    fn free_partner(
        &self,
        owner: PlayerId,
        spec: &ExtraLinesSpec,
        site: Footprint,
        taken: impl Fn(EntityId) -> bool,
    ) -> Option<EntityId> {
        self.touched_structures(site)
            .filter(|&id| self.can_serve(owner, spec, id) && !taken(id))
            .min()
    }

    /// The structure a new module of `owner` with `spec` on `site` would serve, if any. It reads
    /// only the owner's own structures, which a player always knows.
    pub(crate) fn partner_at(
        &self,
        owner: PlayerId,
        spec: &ExtraLinesSpec,
        site: Footprint,
    ) -> Option<EntityId> {
        self.free_partner(owner, spec, site, |structure| {
            self.entities
                .values()
                .any(|module| module.is_alive() && module.serves == Some(structure))
        })
    }

    /// Units `structure` trains at the same time, as of the latest tick's start: 1, and what the
    /// module beside it adds.
    #[must_use]
    pub fn production_lines(&self, structure: EntityId) -> usize {
        self.production.self_driven.extra_lines.lines_of(structure)
    }

    /// The player's view of `module` and the structure it serves; `None` for an entity that is no
    /// finished module.
    pub(crate) fn module_link(&self, module: &Entity) -> Option<ModuleLinkView> {
        let spec = self.extra_lines_spec(module.unit_type_id)?;
        let standing = |id: &EntityId| self.entities.get(id).is_some_and(Entity::is_alive);
        module.is_completed.then(|| ModuleLinkView {
            module: module.id,
            serves: module.serves.filter(standing),
            extra_lines: spec.lines,
        })
    }
}
