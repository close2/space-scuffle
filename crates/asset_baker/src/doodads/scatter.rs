//! The decoration scatter (plan `docs/plans/2026-12-16-map-look.md` D-9, WP5): fills a map's
//! sidecar with unlocked placements by Bridson's Poisson-disc sampling, keeping every `locked`
//! entry the author placed by hand.
//!
//! # Responsibility
//! [`scatter`] runs one pass per class, the tallest first ([`SpriteClass::ALL`], then decals).
//! A pass samples the whole map by Bridson's algorithm (R. Bridson, "Fast Poisson Disk Sampling
//! in Arbitrary Dimensions", SIGGRAPH 2007 sketches) at the class's largest spacing, shuffles
//! the samples, and walks them: at each sample it draws a scale and a yaw, picks one of the
//! class's looks that may stand there, and keeps it if it is at least the larger visual
//! footprint away from every placement of its draw kind (sprites against sprites, decals
//! against decals). A pass stops at its density (the rule set's placements per 100 cells on
//! which some look of the class may stand) or when the samples run out.
//!
//! # How it fits
//! `asset_baker scatter-decor` calls it and writes the sidecar; the map editor's "scatter in
//! region" (WP6) calls [`scatter_region`], the same passes restricted to a [`ScatterRegion`]. Every placement it keeps passes the shared per-placement checks of
//! [`super::decor`], and the whole result is validated by [`super::decor::validate`] before it
//! is returned, so a scatter can never write a file the loader refuses.
//!
//! # Invariants
//! - **Deterministic on every host.** All randomness comes from one `ChaCha8Rng` seeded from
//!   the file's seed; sampling, spacing and every rule test run on integers in 1/64 unit, so
//!   the same seed, catalog and map give byte-identical files.
//! - Locked entries are kept unchanged and in their file order, before every scattered entry.
//! - Within one class, samples are a Poisson-disc set at the class's largest scaled footprint,
//!   so the spacing test only ever refuses a sample because of another class or a locked entry.

use super::decor::{
    check_sprite, validate, DecorError, DecorFile, Placement, ScatterRecord, DECAL_SLOTS_PER_CELL,
    DECOR_FORMAT_VERSION, MAX_DECALS_PER_MAP, MAX_SPRITES_PER_MAP, POSITION_STEPS_PER_UNIT,
};
use super::site::DecorSite;
use super::{
    DecalLayer, DoodadLook, DoodadTheme, ScatterRules, SpriteClass, SpriteLayer,
    DECAL_MAX_SIDE_UNITS,
};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

/// Candidates Bridson's algorithm tries around an active sample before retiring it (the
/// paper's `k`).
const BRIDSON_ATTEMPTS: u32 = 30;

/// The draws of one scatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScatterRequest<'a> {
    /// The terrain theme's slug (the sidecar's `theme`).
    pub theme_slug: &'a str,
    /// The name of the rule set in the theme's `scatter_rules`.
    pub rules: &'a str,
    /// The seed of the scatter's `ChaCha8Rng`.
    pub seed: u64,
}

/// Re-scatters `existing` (or an empty file when `None`) on the map `site`: keeps its locked
/// entries and replaces every unlocked one by a fresh scatter of `request`'s rule set and seed.
///
/// # Errors
/// [`DecorError::UnknownRules`] for a rule set the theme lacks, and any [`DecorError`] the
/// locked entries alone break.
pub fn scatter(
    existing: Option<&DecorFile>,
    request: &ScatterRequest<'_>,
    theme: &DoodadTheme,
    site: &DecorSite,
) -> Result<DecorFile, DecorError> {
    let rules = theme
        .rules(request.rules)
        .ok_or_else(|| DecorError::UnknownRules {
            name: request.rules.to_string(),
        })?;
    let locked: Vec<Placement> = existing.map_or_else(Vec::new, |file| {
        file.placements
            .iter()
            .filter(|p| p.locked)
            .cloned()
            .collect()
    });
    let mut file = DecorFile {
        format_version: DECOR_FORMAT_VERSION,
        theme: request.theme_slug.to_string(),
        scatter: Some(ScatterRecord {
            seed: request.seed,
            rules: request.rules.to_string(),
        }),
        placements: locked,
    };
    validate(&file, request.theme_slug, theme, site)?;
    let mut state = ScatterState::new(&file, theme, site);
    let mut rng = ChaCha8Rng::seed_from_u64(request.seed);
    for class in SpriteClass::ALL {
        let layers: Vec<SpriteLayer<'_>> = theme
            .sprite_layers()
            .into_iter()
            .filter(|l| l.class == class)
            .collect();
        scatter_sprites(
            &mut state,
            &mut rng,
            rules,
            (class, &layers),
            &mut file,
            None,
        );
    }
    scatter_decals(
        &mut state,
        &mut rng,
        rules,
        &theme.decal_layers(),
        &mut file,
        None,
    );
    validate(&file, request.theme_slug, theme, site)?;
    Ok(file)
}

/// A set of map cells that a region scatter fills (the map editor's brush, plan WP6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScatterRegion {
    /// The map's width in cells (the mask's row length).
    width: u32,
    /// The lowest column and row of the region.
    min: (u32, u32),
    /// The highest column and row of the region.
    max: (u32, u32),
    /// Per map cell, row-major: inside the region.
    mask: Vec<bool>,
}

impl ScatterRegion {
    /// The region of `cells` that lie inside the map `site`, or `None` when none does.
    #[must_use]
    pub fn from_cells(site: &DecorSite, cells: &[(u32, u32)]) -> Option<Self> {
        let (width, height) = (site.width(), site.height());
        let mut region = Self {
            width,
            min: (u32::MAX, u32::MAX),
            max: (0, 0),
            mask: vec![false; (width as usize) * (height as usize)],
        };
        for &(x, y) in cells.iter().filter(|&&(x, y)| x < width && y < height) {
            region.mask[(y as usize) * (width as usize) + x as usize] = true;
            region.min = (region.min.0.min(x), region.min.1.min(y));
            region.max = (region.max.0.max(x), region.max.1.max(y));
        }
        (region.min.0 <= region.max.0).then_some(region)
    }

    /// True when cell `(x, y)` is in the region.
    #[must_use]
    pub fn contains_cell(&self, x: u32, y: u32) -> bool {
        x < self.width
            && self
                .mask
                .get((y as usize) * (self.width as usize) + x as usize)
                .copied()
                .unwrap_or(false)
    }

    /// True when the point `at` (1/64 unit) of `site` lies in a cell of the region.
    fn contains_point(&self, site: &DecorSite, at: (i32, i32)) -> bool {
        site.cell_of(at.0, at.1)
            .is_some_and(|(x, y)| self.contains_cell(x, y))
    }

    /// The low corner and the size of the region's bounding rectangle, in 1/64 unit.
    fn rect_64ths(&self) -> ((i64, i64), (i64, i64)) {
        let step = i64::from(POSITION_STEPS_PER_UNIT);
        let (x0, y0) = (i64::from(self.min.0), i64::from(self.min.1));
        let (x1, y1) = (i64::from(self.max.0) + 1, i64::from(self.max.1) + 1);
        ((x0 * step, y0 * step), ((x1 - x0) * step, (y1 - y0) * step))
    }

    /// The samples of one pass at spacing `r`: Bridson's over the region's bounding rectangle,
    /// kept where they fall in the region.
    fn samples(&self, site: &DecorSite, r: i64, rng: &mut ChaCha8Rng) -> Vec<(i32, i32)> {
        let (origin, size) = self.rect_64ths();
        let mut samples = bridson_rect(origin, size, r, rng);
        samples.retain(|&at| self.contains_point(site, at));
        samples
    }

    /// The number of `placements` anchored in the region whose look satisfies `of_pass`.
    fn already_in(
        &self,
        site: &DecorSite,
        placements: &[Placement],
        of_pass: impl Fn(&str) -> bool,
    ) -> usize {
        placements
            .iter()
            .filter(|p| of_pass(&p.look) && self.contains_point(site, (p.x_64ths, p.z_64ths)))
            .count()
    }
}

/// Scatters the rule set and seed of `request` into `region` of the map `site`, around every
/// placement of `existing` (the map editor's "scatter in brush region", plan WP6). The passes
/// are [`scatter`]'s, restricted to the region: each class fills the region's eligible cells to
/// its density, counting the placements already anchored there, and keeps its spacing from
/// every existing placement. Returns only the new placements, every one `locked` (placed by the
/// author's hand, so a whole-map re-scatter keeps them); `existing` followed by them passes
/// [`validate`].
///
/// # Errors
/// [`DecorError::UnknownRules`] for a rule set the theme lacks, and any [`DecorError`] that
/// `existing` already breaks.
pub fn scatter_region(
    existing: &DecorFile,
    request: &ScatterRequest<'_>,
    theme: &DoodadTheme,
    site: &DecorSite,
    region: &ScatterRegion,
) -> Result<Vec<Placement>, DecorError> {
    let rules = theme
        .rules(request.rules)
        .ok_or_else(|| DecorError::UnknownRules {
            name: request.rules.to_string(),
        })?;
    validate(existing, request.theme_slug, theme, site)?;
    let mut file = existing.clone();
    let mut state = ScatterState::new(&file, theme, site);
    let mut rng = ChaCha8Rng::seed_from_u64(request.seed);
    for class in SpriteClass::ALL {
        let layers: Vec<SpriteLayer<'_>> = theme
            .sprite_layers()
            .into_iter()
            .filter(|l| l.class == class)
            .collect();
        scatter_sprites(
            &mut state,
            &mut rng,
            rules,
            (class, &layers),
            &mut file,
            Some(region),
        );
    }
    scatter_decals(
        &mut state,
        &mut rng,
        rules,
        &theme.decal_layers(),
        &mut file,
        Some(region),
    );
    let added = existing.placements.len();
    for placement in &mut file.placements[added..] {
        placement.locked = true;
    }
    validate(&file, request.theme_slug, theme, site)?;
    Ok(file.placements.split_off(added))
}

/// What the passes have placed so far.
struct ScatterState<'a> {
    site: &'a DecorSite,
    /// Sprites placed, for spacing.
    sprites: SpacingIndex,
    /// Decals placed, for spacing.
    decals: SpacingIndex,
    /// Per cell: a decal is anchored there.
    decal_anchor: Vec<bool>,
    /// Per cell: decals whose conservative reach covers it.
    decal_reach: Vec<u8>,
    sprite_count: usize,
    decal_count: usize,
}

impl<'a> ScatterState<'a> {
    /// The state of a file holding only `file`'s (already validated) placements.
    fn new(file: &DecorFile, theme: &DoodadTheme, site: &'a DecorSite) -> Self {
        let cells = (site.width() as usize) * (site.height() as usize);
        let mut state = Self {
            site,
            sprites: SpacingIndex::new(site),
            decals: SpacingIndex::new(site),
            decal_anchor: vec![false; cells],
            decal_reach: vec![0; cells],
            sprite_count: 0,
            decal_count: 0,
        };
        for placement in &file.placements {
            let Some(look) = theme.look(&placement.look) else {
                continue;
            };
            let spacing = spacing_64ths(look, placement.scale_pct);
            if theme
                .sprite_layers()
                .iter()
                .any(|l| l.look.slug == look.slug)
            {
                state.sprites.insert(placement, spacing);
                state.sprite_count += 1;
            } else {
                state.decals.insert(placement, spacing);
                state.mark_decal(placement, look);
                state.decal_count += 1;
            }
        }
        state
    }

    /// The row-major index of the cell holding `placement`'s anchor, if inside the map.
    fn cell_index(&self, placement: &Placement) -> Option<usize> {
        let (x, y) = self.site.cell_of(placement.x_64ths, placement.z_64ths)?;
        Some((y as usize) * (self.site.width() as usize) + x as usize)
    }

    /// The cells a decal may reach whatever its yaw: the square around its anchor of half side
    /// its half diagonal (a superset of the exact reach [`super::decor::resolve_decals`]
    /// lists).
    fn reach_cells(&self, placement: &Placement, look: &DoodadLook) -> Vec<usize> {
        // Half the diagonal of the scaled square, rounded up: side · 1414/2000 in 1/64 unit.
        let side_64ths = i64::from(spacing_64ths(look, placement.scale_pct));
        let reach = (side_64ths * 1414 + 1999) / 2000;
        let step = i64::from(POSITION_STEPS_PER_UNIT);
        let (w, h) = (i64::from(self.site.width()), i64::from(self.site.height()));
        let lo = |c: i32| ((i64::from(c) - reach).div_euclid(step)).max(0);
        let hi = |c: i32, size: i64| ((i64::from(c) + reach - 1).div_euclid(step)).min(size - 1);
        let mut cells = Vec::new();
        for y in lo(placement.z_64ths)..=hi(placement.z_64ths, h) {
            for x in lo(placement.x_64ths)..=hi(placement.x_64ths, w) {
                cells.push(usize::try_from(y * w + x).unwrap_or(usize::MAX));
            }
        }
        cells
    }

    /// Records a decal's anchor and reach.
    fn mark_decal(&mut self, placement: &Placement, look: &DoodadLook) {
        if let Some(cell) = self.cell_index(placement) {
            self.decal_anchor[cell] = true;
        }
        for cell in self.reach_cells(placement, look) {
            if let Some(count) = self.decal_reach.get_mut(cell) {
                *count = count.saturating_add(1);
            }
        }
    }

    /// True when a decal may be added at `placement`: its anchor cell has none, and no cell it
    /// may reach is full.
    fn decal_fits(&self, placement: &Placement, look: &DoodadLook) -> bool {
        let anchor_free = self
            .cell_index(placement)
            .is_some_and(|cell| !self.decal_anchor[cell]);
        anchor_free
            && self.reach_cells(placement, look).iter().all(|&cell| {
                self.decal_reach
                    .get(cell)
                    .is_some_and(|&n| usize::from(n) < DECAL_SLOTS_PER_CELL)
            })
    }
}

/// A uniform bucket grid of placed points and their spacing radii (1/64 unit), for the
/// spacing test.
struct SpacingIndex {
    /// Bucket side in 1/64 unit: the largest spacing any look may have, so a conflicting point
    /// lies in the 3×3 buckets around a candidate.
    bucket: i64,
    columns: i64,
    rows: i64,
    /// Per bucket, `(x, z, radius)` in 1/64 unit.
    points: Vec<Vec<(i64, i64, i64)>>,
}

impl SpacingIndex {
    fn new(site: &DecorSite) -> Self {
        let step = i64::from(POSITION_STEPS_PER_UNIT);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the largest footprint is a few units; its ceiling in 1/64 unit is tiny"
        )]
        let bucket = ((super::SPRITE_MAX_RADIUS_UNITS.max(DECAL_MAX_SIDE_UNITS) * 64.0).ceil()
            as i64)
            .max(1);
        let columns = (i64::from(site.width()) * step + bucket - 1) / bucket;
        let rows = (i64::from(site.height()) * step + bucket - 1) / bucket;
        Self {
            bucket,
            columns,
            rows,
            points: vec![Vec::new(); usize::try_from(columns * rows).unwrap_or(0)],
        }
    }

    fn bucket_of(&self, x: i64, z: i64) -> (i64, i64) {
        (
            x.div_euclid(self.bucket).clamp(0, self.columns - 1),
            z.div_euclid(self.bucket).clamp(0, self.rows - 1),
        )
    }

    fn insert(&mut self, placement: &Placement, radius: i32) {
        let (x, z) = (i64::from(placement.x_64ths), i64::from(placement.z_64ths));
        let (bx, bz) = self.bucket_of(x, z);
        if let Some(list) = usize::try_from(bz * self.columns + bx)
            .ok()
            .and_then(|i| self.points.get_mut(i))
        {
            list.push((x, z, i64::from(radius)));
        }
    }

    /// True when `placement` with spacing `radius` is at least the larger radius away from every
    /// stored point.
    fn is_clear(&self, placement: &Placement, radius: i32) -> bool {
        let (x, z) = (i64::from(placement.x_64ths), i64::from(placement.z_64ths));
        let (bx, bz) = self.bucket_of(x, z);
        for nz in (bz - 1).max(0)..=(bz + 1).min(self.rows - 1) {
            for nx in (bx - 1).max(0)..=(bx + 1).min(self.columns - 1) {
                let Some(list) = usize::try_from(nz * self.columns + nx)
                    .ok()
                    .and_then(|i| self.points.get(i))
                else {
                    continue;
                };
                for &(px, pz, pr) in list {
                    let r = pr.max(i64::from(radius));
                    if (px - x).pow(2) + (pz - z).pow(2) < r * r {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// A look's spacing at `scale_pct`, in 1/64 unit, rounded up: its scaled `footprint_units`
/// (a sprite's visual radius, a decal's side).
#[expect(
    clippy::cast_possible_truncation,
    reason = "a footprint of at most a few units times at most 400 % is far inside i32"
)]
fn spacing_64ths(look: &DoodadLook, scale_pct: u16) -> i32 {
    (look.footprint_units * f32::from(scale_pct) * 0.64).ceil() as i32
}

/// Bridson's Poisson-disc sampling of the map `site` at spacing `r` (1/64 unit): every two
/// samples are at least `r` apart, and no point of the map is farther than `2r` from a sample.
/// Integer arithmetic throughout; samples in generation order.
fn bridson(site: &DecorSite, spacing: i64, rng: &mut ChaCha8Rng) -> Vec<(i32, i32)> {
    let step = i64::from(POSITION_STEPS_PER_UNIT);
    let size = (
        i64::from(site.width()) * step,
        i64::from(site.height()) * step,
    );
    bridson_rect((0, 0), size, spacing, rng)
}

/// [`bridson`] over the rectangle of `size` (1/64 unit) whose low corner is `origin`. With the
/// origin at 0 and the map's size it draws exactly as [`bridson`] does.
fn bridson_rect(
    origin: (i64, i64),
    (w, h): (i64, i64),
    spacing: i64,
    rng: &mut ChaCha8Rng,
) -> Vec<(i32, i32)> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let r = spacing.max(1);
    // A grid cell's diagonal is at most r (707/1000 < 1/sqrt 2), so it holds at most one sample,
    // and a conflicting sample lies within two cells (r / s <= 2 for every r >= 1).
    let cell = (r * 707 / 1000).max(1);
    let (gw, gh) = ((w + cell - 1) / cell, (h + cell - 1) / cell);
    let mut grid: Vec<Option<usize>> = vec![None; usize::try_from(gw * gh).unwrap_or(0)];
    let mut samples: Vec<(i64, i64)> = Vec::new();
    let mut active: Vec<usize> = Vec::new();
    let add = |p: (i64, i64),
               grid: &mut Vec<Option<usize>>,
               samples: &mut Vec<(i64, i64)>,
               active: &mut Vec<usize>| {
        let index = usize::try_from((p.1 / cell) * gw + p.0 / cell).unwrap_or(usize::MAX);
        if let Some(slot) = grid.get_mut(index) {
            *slot = Some(samples.len());
        }
        active.push(samples.len());
        samples.push(p);
    };
    let first = (rng.gen_range::<i64, _>(0..w), rng.gen_range::<i64, _>(0..h));
    add(first, &mut grid, &mut samples, &mut active);
    while !active.is_empty() {
        let which = pick(rng, active.len());
        let origin = samples[active[which]];
        let mut found = None;
        for _ in 0..BRIDSON_ATTEMPTS {
            let candidate = annulus_point(origin, r, rng);
            if !(0..w).contains(&candidate.0) || !(0..h).contains(&candidate.1) {
                continue;
            }
            if far_enough(&grid, &samples, (gw, gh), cell, candidate, r) {
                found = Some(candidate);
                break;
            }
        }
        match found {
            Some(point) => add(point, &mut grid, &mut samples, &mut active),
            None => {
                active.swap_remove(which);
            }
        }
    }
    samples
        .into_iter()
        .map(|(x, z)| {
            (
                i32::try_from(x + origin.0).unwrap_or(i32::MAX),
                i32::try_from(z + origin.1).unwrap_or(i32::MAX),
            )
        })
        .collect()
}

/// A uniform point of the annulus `[r, 2r]` around `origin`, by rejection from the square.
fn annulus_point(origin: (i64, i64), r: i64, rng: &mut ChaCha8Rng) -> (i64, i64) {
    loop {
        let dx = rng.gen_range::<i64, _>(-2 * r..=2 * r);
        let dz = rng.gen_range::<i64, _>(-2 * r..=2 * r);
        let d2 = dx * dx + dz * dz;
        if d2 >= r * r && d2 <= 4 * r * r {
            return (origin.0 + dx, origin.1 + dz);
        }
    }
}

/// True when no sample in the grid lies closer than `r` to `q`.
fn far_enough(
    grid: &[Option<usize>],
    samples: &[(i64, i64)],
    (gw, gh): (i64, i64),
    cell: i64,
    point: (i64, i64),
    spacing: i64,
) -> bool {
    let (cx, cz) = (point.0 / cell, point.1 / cell);
    for z in (cz - 2).max(0)..=(cz + 2).min(gh - 1) {
        for x in (cx - 2).max(0)..=(cx + 2).min(gw - 1) {
            let Some(Some(index)) = usize::try_from(z * gw + x).ok().and_then(|c| grid.get(c))
            else {
                continue;
            };
            let other = samples[*index];
            if (other.0 - point.0).pow(2) + (other.1 - point.1).pow(2) < spacing * spacing {
                return false;
            }
        }
    }
    true
}

/// The pass's target: `density` per 100 of `eligible` cells, rounded down.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a cell count and a density in [0, 100] give a small non-negative count"
)]
fn target(density: f32, eligible: usize) -> usize {
    (f64::from(density) * eligible as f64 / 100.0).floor() as usize
}

/// A placement of `look` at `(x, z)` with the draws `scale_pct` and `yaw_deg`.
fn candidate(look: &DoodadLook, (x, z): (i32, i32), scale_pct: u16, yaw_deg: i16) -> Placement {
    Placement {
        look: look.slug.clone(),
        x_64ths: x,
        z_64ths: z,
        yaw_deg,
        scale_pct,
        locked: false,
    }
}

/// The centre of cell `(x, y)` in 1/64 unit.
fn cell_centre(x: u32, y: u32) -> (i32, i32) {
    let step = POSITION_STEPS_PER_UNIT;
    let c = |v: u32| i32::try_from(v).unwrap_or(i32::MAX) * step + step / 2;
    (c(x), c(y))
}

/// The scale and yaw draws of one sample.
fn draw(rng: &mut ChaCha8Rng, rules: &ScatterRules) -> (u16, i16) {
    let (lo, hi) = rules.scale_pct;
    (
        rng.gen_range::<u16, _>(lo..=hi),
        rng.gen_range::<i16, _>(0..360),
    )
}

/// The scale range's largest value in percent.
fn max_scale(rules: &ScatterRules) -> u16 {
    rules.scale_pct.1
}

/// One sprite class's pass.
fn scatter_sprites(
    state: &mut ScatterState<'_>,
    rng: &mut ChaCha8Rng,
    rules: &ScatterRules,
    (class, layers): (SpriteClass, &[SpriteLayer<'_>]),
    file: &mut DecorFile,
    region: Option<&ScatterRegion>,
) {
    let density = rules.sprite_density(class);
    if layers.is_empty() || density <= 0.0 {
        return;
    }
    let fits = |state: &ScatterState<'_>, layer: &SpriteLayer<'_>, p: &Placement| {
        check_sprite(0, p, layer, state.site).is_ok()
    };
    let eligible = count_cells(state.site, region, |at| {
        layers
            .iter()
            .any(|l| fits(state, l, &candidate(l.look, at, 100, 0)))
    });
    let present = region.map_or(0, |region| {
        region.already_in(state.site, &file.placements, |look| {
            layers.iter().any(|l| l.look.slug == look)
        })
    });
    let goal = target(density, eligible).saturating_sub(present);
    let r = layers
        .iter()
        .map(|l| spacing_64ths(l.look, max_scale(rules)))
        .max()
        .unwrap_or(1);
    let mut samples = pass_samples(state.site, region, i64::from(r), rng);
    shuffle(&mut samples, rng);
    let mut placed = 0;
    for at in samples {
        if placed == goal || state.sprite_count == MAX_SPRITES_PER_MAP {
            break;
        }
        let (scale, yaw) = draw(rng, rules);
        let options: Vec<&SpriteLayer<'_>> = layers
            .iter()
            .filter(|l| fits(state, l, &candidate(l.look, at, scale, yaw)))
            .collect();
        if options.is_empty() {
            continue;
        }
        let layer = options[pick(rng, options.len())];
        let p = candidate(layer.look, at, scale, yaw);
        let spacing = spacing_64ths(layer.look, scale);
        if !state.sprites.is_clear(&p, spacing) {
            continue;
        }
        state.sprites.insert(&p, spacing);
        state.sprite_count += 1;
        file.placements.push(p);
        placed += 1;
    }
}

/// The decal pass.
fn scatter_decals(
    state: &mut ScatterState<'_>,
    rng: &mut ChaCha8Rng,
    rules: &ScatterRules,
    layers: &[DecalLayer<'_>],
    file: &mut DecorFile,
    region: Option<&ScatterRegion>,
) {
    if layers.is_empty() || rules.decals_per_100_cells <= 0.0 {
        return;
    }
    let site = state.site;
    let surface_ok = |look: &DoodadLook, at: (i32, i32)| {
        site.cell_of(at.0, at.1)
            .and_then(|(x, y)| site.cell(x, y))
            .is_some_and(|cell| {
                look.surfaces
                    .contains(super::decor::surface_letter(cell.kind))
            })
    };
    let eligible = count_cells(site, region, |at| {
        layers.iter().any(|l| surface_ok(l.look, at))
    });
    let present = region.map_or(0, |region| {
        region.already_in(site, &file.placements, |look| {
            layers.iter().any(|l| l.look.slug == look)
        })
    });
    let goal = target(rules.decals_per_100_cells, eligible).saturating_sub(present);
    let r = layers
        .iter()
        .map(|l| spacing_64ths(l.look, max_scale(rules)))
        .max()
        .unwrap_or(1);
    let mut samples = pass_samples(site, region, i64::from(r), rng);
    shuffle(&mut samples, rng);
    let mut placed = 0;
    for at in samples {
        if placed == goal || state.decal_count == MAX_DECALS_PER_MAP {
            break;
        }
        let (scale, yaw) = draw(rng, rules);
        let options: Vec<&DecalLayer<'_>> = layers
            .iter()
            .filter(|l| {
                let side = l.look.footprint_units * f32::from(scale) / 100.0;
                let p = candidate(l.look, at, scale, yaw);
                side <= DECAL_MAX_SIDE_UNITS
                    && surface_ok(l.look, at)
                    && state.decal_fits(&p, l.look)
            })
            .collect();
        if options.is_empty() {
            continue;
        }
        let layer = options[pick(rng, options.len())];
        let p = candidate(layer.look, at, scale, yaw);
        let spacing = spacing_64ths(layer.look, scale);
        if !state.decals.is_clear(&p, spacing) {
            continue;
        }
        state.decals.insert(&p, spacing);
        state.mark_decal(&p, layer.look);
        state.decal_count += 1;
        file.placements.push(p);
        placed += 1;
    }
}

/// One pass's samples at spacing `r`: over the whole map, or over `region` only.
fn pass_samples(
    site: &DecorSite,
    region: Option<&ScatterRegion>,
    r: i64,
    rng: &mut ChaCha8Rng,
) -> Vec<(i32, i32)> {
    match region {
        None => bridson(site, r, rng),
        Some(region) => region.samples(site, r, rng),
    }
}

/// The number of cells (of `region`, or of the whole map) whose centre satisfies `eligible`.
fn count_cells(
    site: &DecorSite,
    region: Option<&ScatterRegion>,
    mut eligible: impl FnMut((i32, i32)) -> bool,
) -> usize {
    let mut count = 0;
    for y in 0..site.height() {
        for x in 0..site.width() {
            if region.is_some_and(|region| !region.contains_cell(x, y)) {
                continue;
            }
            if eligible(cell_centre(x, y)) {
                count += 1;
            }
        }
    }
    count
}

/// A uniform index below `len` (at least 1), drawn as a `u32` so that 64-bit hosts and
/// `wasm32` draw the same (B-140's rule, check C25's for the simulation).
fn pick(rng: &mut ChaCha8Rng, len: usize) -> usize {
    let bound = u32::try_from(len).unwrap_or(u32::MAX).max(1);
    usize::try_from(rng.gen_range::<u32, _>(0..bound)).unwrap_or(0)
}

/// A Fisher–Yates shuffle drawing from `rng` (the same order on every host).
fn shuffle<T>(items: &mut [T], rng: &mut ChaCha8Rng) {
    for i in (1..items.len()).rev() {
        let j = pick(rng, i + 1);
        items.swap(i, j);
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "test fixtures are small and a failed invariant should fail the test"
)]
mod tests {
    use super::super::site::SiteCell;
    use super::*;
    use sim_map::TerrainKind;

    fn site(size: u32) -> DecorSite {
        let cell = SiteCell {
            kind: TerrainKind::Dirt,
            ground_pathable: true,
            los_blocker: false,
            ramp: false,
        };
        DecorSite::from_cells(size, size, vec![cell; (size * size) as usize])
            .expect("invariant: size² cells")
    }

    #[test]
    fn bridson_samples_are_spaced_and_cover_the_map() {
        let site = site(16);
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        let r = 80;
        let samples = bridson(&site, r, &mut rng);
        assert!(samples.len() > 100, "{} samples", samples.len());
        for (i, a) in samples.iter().enumerate() {
            for b in &samples[i + 1..] {
                let d2 = i64::from(a.0 - b.0).pow(2) + i64::from(a.1 - b.1).pow(2);
                assert!(d2 >= r * r, "{a:?} and {b:?} are closer than {r}");
            }
        }
        // Maximality: every point of a coarse lattice is within 2r of a sample.
        for z in (0..1024).step_by(16) {
            for x in (0..1024).step_by(16) {
                let near = samples
                    .iter()
                    .any(|s| i64::from(s.0 - x).pow(2) + i64::from(s.1 - z).pow(2) <= 4 * r * r);
                assert!(near, "({x}, {z}) is farther than 2r from every sample");
            }
        }
    }

    #[test]
    fn bridson_and_shuffle_repeat_for_a_seed_and_differ_between_seeds() {
        let site = site(12);
        let run = |seed| {
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            let mut s = bridson(&site, 50, &mut rng);
            shuffle(&mut s, &mut rng);
            s
        };
        assert_eq!(run(3), run(3));
        assert_ne!(run(3), run(4));
    }

    #[test]
    fn the_spacing_index_uses_the_larger_radius() {
        let site = site(8);
        let mut index = SpacingIndex::new(&site);
        let p = |x: i32| Placement {
            look: "a".into(),
            x_64ths: x,
            z_64ths: 100,
            yaw_deg: 0,
            scale_pct: 100,
            locked: false,
        };
        index.insert(&p(100), 64);
        assert!(!index.is_clear(&p(163), 10));
        assert!(index.is_clear(&p(164), 10));
        assert!(!index.is_clear(&p(199), 100));
        assert!(index.is_clear(&p(200), 100));
    }

    #[test]
    fn targets_round_down() {
        assert_eq!(target(2.5, 99), 2);
        assert_eq!(target(0.0, 1000), 0);
        assert_eq!(target(100.0, 7), 7);
    }
}
