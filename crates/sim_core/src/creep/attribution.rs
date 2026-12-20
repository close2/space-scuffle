//! Whose creep each cell is (plan `2026-12-16-per-faction-creep` D-3): presentation state the
//! client draws each faction's creep with its own look from, derived from the hashed sources
//! and patches and never hashed.
//!
//! # Responsibility
//! [`CreepAttribution`] holds, per map cell, the **holder**: the entity of the oldest live
//! source whose claimed prefix holds the cell. Beside it, one bitset per faction that has had
//! creep this battle; each cell with creep is in exactly one of them:
//! - a cell with creep and support belongs to the faction of its oldest supporting live source
//!   (the lowest [`EntityId`]), read from the source's archetype when it activated;
//! - a cell with creep and no support (receding) belongs to the faction of the newest patch
//!   that holds it, which is the faction of the source whose stop left it unsupported;
//! - a cell without creep belongs to none.
//!
//! # How it fits
//! [`super::CreepWorld`] calls the hooks at the only places the creep changes (evidence V-1):
//! [`CreepAttribution::claim`] wherever a source adds its support to a cell (an initial mask in
//! `CreepWorld::advance`, a growth step in `grow_source`), [`CreepAttribution::release`] and
//! [`CreepAttribution::settle`] when a source stops (`CreepWorld::stop`), and
//! [`CreepAttribution::remove`] when a patch takes a cell's creep away (`recede_patch`). Nothing
//! that decides an outcome reads it: creep stays neutral (5.0.14), and speed, damage, placement
//! and larva read only the creep bits. [`super::CreepWorld::rebuilt_attribution`] recomputes it
//! from the sources and patches alone, and tests compare the two
//! ([`CreepAttribution::agrees_with`]).
//!
//! # The stale holder
//! When a source stops, each cell it held that keeps support needs a new holder: the oldest of
//! its remaining supporters, found by walking the live sources' prefixes in entity order. The
//! walk matters only when the cell's faction may change, that is when a live source of another
//! faction exists. While every live source is of the stopped source's faction, the walk is
//! skipped and the cells are marked [`STALE`]: their faction is exact, only the identity of the
//! holder is deferred. A claim leaves a stale cell stale (its claimer is of the same faction). A
//! source of another faction that activates while any cell is stale resolves every stale cell
//! first, with one walk, so a claim never compares against a stale holder.
//!
//! # Invariants
//! - Every cell with creep is in exactly one faction bitset; no cell without creep is in any.
//! - A cell with support has a holder (an entity or [`STALE`]); a cell without support has
//!   [`NONE`].
//! - Where the holder is not stale, it is the oldest live source whose claimed prefix holds the
//!   cell, and the cell's faction is that source's.
//! - Stale cells exist only while every live source that holds cells is of their faction.
//! - The buffers grow only with the map and with the first creep of each faction, so a world in
//!   steady state allocates nothing here.

use sim_types::{EntityId, FactionId};

use super::{CreepField, CreepSourceState, RecessionPatch};

/// The holder of a cell no source supports.
pub const NONE: u32 = u32::MAX;
/// The holder of a supported cell whose faction is exact but whose oldest supporter is not
/// recorded (see the module docs).
pub const STALE: u32 = u32::MAX - 1;

/// Each creep cell's faction and holder (plan `2026-12-16-per-faction-creep` D-3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreepAttribution {
    /// Per row-major cell, the [`EntityId`] value of its oldest supporting source, [`STALE`] or
    /// [`NONE`].
    holder: Vec<u32>,
    /// One bitset per faction that has had creep, sorted by faction; the field's word layout.
    factions: Vec<(FactionId, Vec<u64>)>,
    /// Cells whose holder stopped while they kept support, awaiting a new holder. Retained; all
    /// clear between calls.
    scratch: Vec<u64>,
    /// How many cells are [`STALE`].
    stale_count: u32,
    /// The faction of every stale cell, while there is one.
    stale_faction: Option<FactionId>,
}

/// Bit `cell` of `words` set (`true`) or cleared.
fn put(words: &mut [u64], cell: u32, on: bool) {
    if let Some(word) = words.get_mut((cell / 64) as usize) {
        let bit = 1 << (cell % 64);
        if on {
            *word |= bit;
        } else {
            *word &= !bit;
        }
    }
}

/// Whether bit `cell` of `words` is set; `false` past the end.
fn get(words: &[u64], cell: u32) -> bool {
    words
        .get((cell / 64) as usize)
        .is_some_and(|word| word & (1 << (cell % 64)) != 0)
}

impl CreepAttribution {
    /// The attribution of a map of `cells` cells: no creep, no holder.
    #[must_use]
    pub fn new(cells: usize) -> Self {
        Self {
            holder: vec![NONE; cells],
            factions: Vec::new(),
            scratch: vec![0; cells.div_ceil(64)],
            stale_count: 0,
            stale_faction: None,
        }
    }

    /// The faction bitsets, sorted by faction: bit `i % 64` of word `i / 64` is set when
    /// row-major cell `i` has that faction's creep. Each has the creep field's word count. A
    /// faction is listed from its first creep of the battle on, even once its creep is gone.
    #[must_use]
    pub fn factions(&self) -> &[(FactionId, Vec<u64>)] {
        &self.factions
    }

    /// The faction whose creep row-major cell `cell` has, if it has creep.
    #[must_use]
    pub fn faction_of(&self, cell: u32) -> Option<FactionId> {
        self.factions
            .iter()
            .find(|(_, words)| get(words, cell))
            .map(|(faction, _)| *faction)
    }

    /// The holder of row-major cell `cell`: the entity value of its oldest supporting source,
    /// [`STALE`], or [`NONE`] (also past the map).
    #[must_use]
    pub fn holder(&self, cell: u32) -> u32 {
        self.holder.get(cell as usize).copied().unwrap_or(NONE)
    }

    /// Whether `self` (kept incrementally) agrees with `rebuilt` (recomputed from the sources
    /// and patches): every faction's bitset is equal, a faction missing from one side reading as
    /// empty, and every holder is equal wherever `self`'s is not [`STALE`].
    #[must_use]
    pub fn agrees_with(&self, rebuilt: &Self) -> bool {
        let words_of = |list: &[(FactionId, Vec<u64>)], faction| {
            list.iter()
                .find(|(f, _)| *f == faction)
                .map(|(_, words)| words.clone())
        };
        let all = self
            .factions
            .iter()
            .chain(&rebuilt.factions)
            .map(|(faction, _)| *faction);
        let bitsets_agree = all.into_iter().all(|faction| {
            let mine = words_of(&self.factions, faction);
            let theirs = words_of(&rebuilt.factions, faction);
            let empty = |w: &Option<Vec<u64>>| w.as_ref().is_none_or(|w| w.iter().all(|&x| x == 0));
            match (&mine, &theirs) {
                (Some(a), Some(b)) => a == b,
                _ => empty(&mine) && empty(&theirs),
            }
        });
        bitsets_agree
            && self.holder.len() == rebuilt.holder.len()
            && self
                .holder
                .iter()
                .zip(&rebuilt.holder)
                .all(|(&mine, &theirs)| mine == STALE || mine == theirs)
    }

    /// Puts creep cell `cell` in `faction`'s bitset, made (all clear) at the faction's first
    /// creep, and in no other.
    fn assign(&mut self, cell: u32, faction: FactionId) {
        let index = match self.factions.binary_search_by_key(&faction, |(f, _)| *f) {
            Ok(index) => index,
            Err(index) => {
                self.factions
                    .insert(index, (faction, vec![0; self.scratch.len()]));
                index
            }
        };
        for (position, (_, bits)) in self.factions.iter_mut().enumerate() {
            put(bits, cell, position == index);
        }
    }

    /// A source of `faction`, entity `entity`, added its support to cell `cell`, whose support
    /// was zero before when `was_unsupported`. It becomes the holder when the cell had none or
    /// it is older than the holder; a stale holder stays (module docs).
    pub(crate) fn claim(
        &mut self,
        cell: u32,
        (entity, faction): (EntityId, FactionId),
        was_unsupported: bool,
    ) {
        let Some(&holder) = self.holder.get(cell as usize) else {
            return;
        };
        if holder == STALE {
            if !was_unsupported {
                return;
            }
            self.stale_count = self.stale_count.saturating_sub(1);
        }
        if was_unsupported || entity.0 < holder {
            if let Some(slot) = self.holder.get_mut(cell as usize) {
                *slot = entity.0;
            }
            self.assign(cell, faction);
        }
    }

    /// A stopping source, entity `entity`, released cell `cell`, which `field` now shows with its
    /// remaining support. A cell it held keeps its faction: with no support left it is the new
    /// patch's, and with support left it awaits [`Self::settle`].
    pub(crate) fn release(&mut self, cell: u32, entity: EntityId, field: &CreepField) {
        let Some(slot) = self.holder.get_mut(cell as usize) else {
            return;
        };
        if *slot != entity.0 && *slot != STALE {
            return;
        }
        if field.unsupported(cell) {
            if *slot == STALE {
                self.stale_count = self.stale_count.saturating_sub(1);
            }
            *slot = NONE;
        } else if *slot == entity.0 {
            put(&mut self.scratch, cell, true);
        }
    }

    /// Gives every cell [`Self::release`] marked its new holder, after a source of `faction`
    /// stopped. With a live source of another faction, the live sources' prefixes are walked
    /// in entity order and each marked cell takes the first (oldest) source holding it, and its
    /// faction; otherwise the cells keep their faction and become [`STALE`].
    // PERFORMANCE RATIONALE:
    // Why: A stop must find, for each cell it held that keeps support, the oldest remaining
    //      supporter, and stops happen every time a generating unit moves.
    // What: One holder per cell instead of a list of supporters per cell; the walk over the live
    //       prefixes runs only when the faction can change (another faction's source is live),
    //       and is skipped as `STALE` otherwise.
    // Trade-off: A stop in a battle with two creep factions costs the sum of the live prefixes,
    //            and a stale cell's holder is unknown until another faction's source activates.
    pub(crate) fn settle(&mut self, faction: FactionId, sources: &[CreepSourceState]) {
        if self.scratch.iter().all(|&word| word == 0) {
            return;
        }
        if sources.iter().all(|source| source.faction == faction) {
            self.mark_stale(faction);
            return;
        }
        for source in sources {
            for &cell in source.claimed() {
                if get(&self.scratch, cell) {
                    put(&mut self.scratch, cell, false);
                    if let Some(slot) = self.holder.get_mut(cell as usize) {
                        *slot = source.entity.0;
                    }
                    self.assign(cell, source.faction);
                }
            }
        }
        // Every marked cell keeps support, so the walk found a holder for each; a cell it did
        // not find (a broken support count) keeps its faction and is marked stale.
        self.mark_stale(faction);
    }

    /// Makes every cell marked in the scratch [`STALE`], keeping its faction `faction`, and
    /// clears the scratch.
    fn mark_stale(&mut self, faction: FactionId) {
        let mut marked = false;
        for (index, word) in self.scratch.iter_mut().enumerate() {
            let mut bits = std::mem::take(word);
            while bits != 0 {
                let cell = index * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if let Some(slot) = self.holder.get_mut(cell) {
                    *slot = STALE;
                    self.stale_count += 1;
                    marked = true;
                }
            }
        }
        if marked {
            self.stale_faction = Some(faction);
        }
    }

    /// Resolves every [`STALE`] cell before a source of `faction` activates, when the stale cells
    /// are of another faction: one walk over the live sources in entity order gives each its
    /// oldest supporter. Does nothing otherwise.
    pub(crate) fn resolve_stale(&mut self, faction: FactionId, sources: &[CreepSourceState]) {
        if self.stale_count == 0 || self.stale_faction == Some(faction) {
            return;
        }
        for source in sources {
            for &cell in source.claimed() {
                if let Some(slot) = self.holder.get_mut(cell as usize) {
                    if *slot == STALE {
                        *slot = source.entity.0;
                    }
                }
            }
        }
        self.stale_count = 0;
        self.stale_faction = None;
    }

    /// A patch took cell `cell`'s creep away: it leaves every faction's bitset.
    pub(crate) fn remove(&mut self, cell: u32) {
        for (_, bits) in &mut self.factions {
            put(bits, cell, false);
        }
        if let Some(slot) = self.holder.get_mut(cell as usize) {
            *slot = NONE;
        }
    }

    /// The attribution recomputed with no history from `field`, the live `sources` (sorted by
    /// entity) and the `patches` (in creation order): each supported cell takes the first
    /// source whose claimed prefix holds it, and each unsupported creep cell the newest patch
    /// that holds it.
    #[must_use]
    pub(crate) fn rebuilt(
        field: &CreepField,
        sources: &[CreepSourceState],
        patches: &[RecessionPatch],
    ) -> Self {
        let cells = field.support().len();
        let mut rebuilt = Self::new(cells);
        for source in sources {
            for &cell in source.claimed() {
                if rebuilt.holder(cell) == NONE && field.has_creep_index(cell) {
                    if let Some(slot) = rebuilt.holder.get_mut(cell as usize) {
                        *slot = source.entity.0;
                    }
                    rebuilt.assign(cell, source.faction);
                }
            }
        }
        for patch in patches.iter().rev() {
            for &cell in &patch.cells {
                if field.unsupported(cell)
                    && field.has_creep_index(cell)
                    && rebuilt.faction_of(cell).is_none()
                {
                    rebuilt.assign(cell, patch.faction);
                }
            }
        }
        rebuilt
    }
}

#[cfg(test)]
mod tests {
    use super::{CreepAttribution, NONE, STALE};
    use sim_types::{EntityId, FactionId};

    const A: FactionId = FactionId(2);
    const B: FactionId = FactionId(3);

    #[test]
    fn a_claim_takes_an_empty_cell_and_an_older_source_takes_a_held_one() {
        let mut attribution = CreepAttribution::new(70);
        attribution.claim(65, (EntityId(9), B), true);
        assert_eq!(attribution.holder(65), 9);
        assert_eq!(attribution.faction_of(65), Some(B));
        attribution.claim(65, (EntityId(12), A), false);
        assert_eq!(
            attribution.holder(65),
            9,
            "a younger source does not repaint"
        );
        assert_eq!(attribution.faction_of(65), Some(B));
        attribution.claim(65, (EntityId(4), A), false);
        assert_eq!(attribution.holder(65), 4, "an older source takes the cell");
        assert_eq!(attribution.faction_of(65), Some(A));
        assert_eq!(attribution.factions().len(), 2);
        assert_eq!(attribution.factions()[1].1[1], 0, "it left B's bitset");
        attribution.remove(65);
        assert_eq!(attribution.faction_of(65), None);
        assert_eq!(attribution.holder(65), NONE);
        assert_eq!(attribution.holder(700), NONE, "past the map");
    }

    #[test]
    fn a_stale_cell_keeps_its_faction_and_a_claim_leaves_it_stale() {
        let mut attribution = CreepAttribution::new(8);
        attribution.claim(3, (EntityId(5), A), true);
        // A settle with no other faction live marks the cell stale.
        super::put(&mut attribution.scratch, 3, true);
        attribution.settle(A, &[]);
        assert_eq!(attribution.holder(3), STALE);
        assert_eq!(attribution.faction_of(3), Some(A));
        attribution.claim(3, (EntityId(1), A), false);
        assert_eq!(
            attribution.holder(3),
            STALE,
            "a supported stale cell stays stale"
        );
        attribution.claim(3, (EntityId(7), A), true);
        assert_eq!(
            attribution.holder(3),
            7,
            "an unsupported cell takes its claimer"
        );
    }
}
