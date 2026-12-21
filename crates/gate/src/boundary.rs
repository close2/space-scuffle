//! The boundary verdict: whether a change to the simulation crates leaves what the client side
//! reads unchanged, so the downstream client suites need not run (plan
//! `docs/plans/2026-12-19-gate-boundary-and-sim-split.md` §3 D-1, D-2, D-7).
//!
//! # Responsibility
//! Two pure computations:
//! - [`api_fingerprint`]: the SHA-256 of the sorted public surface of one crate's sources (D-2),
//!   from the text of every `.rs` file under its `src/`. Bodies, private items, doc comments,
//!   whitespace, comments and `#[cfg(test)]` items do not count; signatures, every field and
//!   variant of a public type, constant initializers, trait impls, `use` re-exports, module
//!   declarations, macros and the file list do.
//! - [`verdict`]: [`BoundaryVerdict::Stable`] only when no fail-safe row of D-7 (F-1 to F-10)
//!   holds; otherwise [`BoundaryVerdict::Unstable`] with every [`Cause`] found.
//!
//! # How it fits
//! The runner reads the two versions of the changed guarded crates' sources from Git
//! (`Git::files_at`) and of the committed digest file, and calls [`verdict`]; `select.rs` prunes
//! by reason only on a `Stable` verdict (D-4) and adds the digest target, whose run proves the
//! committed digest still matches the head tree (D-1 (b)); `explain.rs` prints the verdict and
//! its causes. The module reads no file and starts no process, so every row is unit-tested on
//! synthetic sources below.
//!
//! # Invariants
//! - Uncertain means unstable: a file that does not parse, sources that were not or could not be
//!   read, a missing digest on either side, or any complete-suite cause gives `Unstable`.
//! - The fingerprint depends only on parsed tokens and file paths, never on formatting, item
//!   order within a file, or comments.
//! - An added, removed or renamed source file always changes the fingerprint.

use crate::catalog::BoundarySpec;
use crate::manifest_diff::{classify_manifest, ManifestChange};
use crate::select::{Change, CompleteCause, FileVersions};
use crate::tier::Tier;
use crate::workspace::Workspace;
use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::ToTokens;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use syn::{ImplItem, Item, ItemImpl, ItemTrait, Meta, TraitItem, Visibility};

/// The SHA-256 of a crate's sorted public-surface entries ([`api_fingerprint`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Why a crate's sources have no fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BoundaryError {
    /// A source file is not Rust `syn` can parse (F-3).
    #[error("{path} does not parse: {message}")]
    Parse {
        /// The file, relative to the repository root.
        path: String,
        /// `syn`'s message for the first error.
        message: String,
    },
}

/// One reason the boundary skip is off (plan D-7); [`Cause::row`] names its row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// F-1: the catalog has no `boundary` section.
    NoSection,
    /// F-1: `--no-boundary` or `SPACE_SCUFFLE_GATE_NO_BOUNDARY=1`.
    OptedOut,
    /// F-2: the tier never prunes (`quick`, `full`).
    Tier(Tier),
    /// F-3: a source file of a guarded crate does not parse on one side.
    Parse {
        /// Which side: `base` or `head`.
        side: &'static str,
        /// The file and `syn`'s message.
        error: BoundaryError,
    },
    /// F-4: the public-API fingerprint of this guarded crate differs between base and head.
    Api {
        /// The crate.
        krate: String,
    },
    /// F-5: the committed digest file is missing on a side or differs between them.
    Digest {
        /// What is wrong with it.
        why: String,
    },
    /// F-6: the catalog's digest target is not a test target of the workspace.
    DigestTarget {
        /// The target as the catalog names it.
        target: String,
    },
    /// F-7: a guarded crate's build script changed, or its manifest outside its dev sections.
    Build {
        /// The changed file.
        path: String,
    },
    /// F-8: the change selects the complete suite.
    Complete {
        /// The complete-suite cause, as `explain` prints it.
        why: String,
    },
    /// F-9: the base revision cannot be read.
    BaseUnreadable {
        /// The error.
        why: String,
    },
    /// F-10: a Git or I/O error while reading either version, or the sources were not read.
    Read {
        /// The error.
        why: String,
    },
}

impl Cause {
    /// The row of plan D-7 this cause is (`F-1` to `F-10`).
    #[must_use]
    pub fn row(&self) -> &'static str {
        match self {
            Self::NoSection | Self::OptedOut => "F-1",
            Self::Tier(_) => "F-2",
            Self::Parse { .. } => "F-3",
            Self::Api { .. } => "F-4",
            Self::Digest { .. } => "F-5",
            Self::DigestTarget { .. } => "F-6",
            Self::Build { .. } => "F-7",
            Self::Complete { .. } => "F-8",
            Self::BaseUnreadable { .. } => "F-9",
            Self::Read { .. } => "F-10",
        }
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let row = self.row();
        match self {
            Self::NoSection => write!(f, "{row}: the catalog has no boundary section"),
            Self::OptedOut => write!(
                f,
                "{row}: --no-boundary or SPACE_SCUFFLE_GATE_NO_BOUNDARY=1 is set"
            ),
            Self::Tier(tier) => write!(f, "{row}: the {tier} tier never prunes"),
            Self::Parse { side, error } => write!(f, "{row}: {side}: {error}"),
            Self::Api { krate } => write!(f, "{row}: API of {krate} changed"),
            Self::Digest { why } => write!(f, "{row}: digest file {why}"),
            Self::DigestTarget { target } => {
                write!(
                    f,
                    "{row}: digest target {target} is not a workspace test target"
                )
            }
            Self::Build { path } => write!(f, "{row}: {path} changed"),
            Self::Complete { why } => write!(f, "{row}: complete suite ({why})"),
            Self::BaseUnreadable { why } => write!(f, "{row}: the base cannot be read: {why}"),
            Self::Read { why } => write!(f, "{row}: cannot read the sources: {why}"),
        }
    }
}

/// Whether the boundary skip may prune, and if not, why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundaryVerdict {
    /// Every changed guarded crate keeps its public API and the digest file is unchanged.
    Stable,
    /// At least one fail-safe row holds; every cause found, in row order.
    Unstable(Vec<Cause>),
}

impl BoundaryVerdict {
    /// Whether the verdict lets the selection prune.
    #[must_use]
    pub fn is_stable(&self) -> bool {
        *self == Self::Stable
    }
}

impl fmt::Display for BoundaryVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stable => f.write_str("stable (public API and digest file unchanged)"),
            Self::Unstable(causes) => {
                let causes: Vec<String> = causes.iter().map(ToString::to_string).collect();
                write!(f, "unstable: {}", causes.join("; "))
            }
        }
    }
}

/// The `.rs` files under one guarded crate's `src/` on both sides of a change, by path relative
/// to the repository root.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrateSources {
    /// The files at the base revision.
    pub base: BTreeMap<String, String>,
    /// The files after the change.
    pub head: BTreeMap<String, String>,
}

/// What the runner read for a verdict: the changed guarded crates' sources and the digest file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuardedSources {
    /// The sources of every changed guarded crate, by crate name.
    pub crates: BTreeMap<String, CrateSources>,
    /// The two versions of the committed digest file.
    pub digest: FileVersions,
}

/// Why the runner could not read [`GuardedSources`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceFailure {
    /// F-9: the base revision cannot be read (unknown revision, shallow clone).
    BaseUnreadable(String),
    /// F-10: Git or I/O failed while reading either version.
    Read(String),
}

/// Everything [`verdict`] judges.
#[derive(Clone, Copy, Debug)]
pub struct VerdictInputs<'a> {
    /// The catalog's `boundary` section.
    pub spec: Option<&'a BoundarySpec>,
    /// `--no-boundary` or its environment variable.
    pub opted_out: bool,
    /// The tier being selected.
    pub tier: Tier,
    /// The change, with the versions of its manifests (`Change::contents`).
    pub change: &'a Change,
    /// The workspace, for crate directories and the digest target.
    pub workspace: &'a Workspace,
    /// The complete-suite cause of the selection without pruning, if any.
    pub complete: Option<&'a CompleteCause>,
    /// The sources, when the runner read them (only when [`cheap_causes`] found none).
    pub sources: Option<&'a Result<GuardedSources, SourceFailure>>,
}

/// The guarded crates with a changed file in `change`, by name.
#[must_use]
pub fn changed_guarded(
    spec: &BoundarySpec,
    change: &Change,
    workspace: &Workspace,
) -> BTreeSet<String> {
    change
        .paths
        .iter()
        .filter_map(|path| workspace.package_of_path(path))
        .filter(|package| spec.guarded.contains(&package.name))
        .map(|package| package.name.clone())
        .collect()
}

/// The causes that need no source read: F-1, F-2, F-6, F-7 and F-8.
#[must_use]
pub fn cheap_causes(inputs: &VerdictInputs<'_>) -> Vec<Cause> {
    let mut causes = Vec::new();
    let Some(spec) = inputs.spec else {
        causes.push(Cause::NoSection);
        return causes;
    };
    if inputs.opted_out {
        causes.push(Cause::OptedOut);
    }
    if matches!(inputs.tier, Tier::Quick | Tier::Full) {
        causes.push(Cause::Tier(inputs.tier));
    }
    if !inputs
        .workspace
        .test_targets()
        .any(|target| target.id == spec.digest_target)
    {
        causes.push(Cause::DigestTarget {
            target: spec.digest_target.to_string(),
        });
    }
    for krate in changed_guarded(spec, inputs.change, inputs.workspace) {
        let Some(package) = inputs.workspace.package(&krate) else {
            continue;
        };
        let build = format!("{}/build.rs", package.dir);
        if inputs.change.paths.contains(&build) {
            causes.push(Cause::Build { path: build });
        }
        let manifest = format!("{}/Cargo.toml", package.dir);
        if inputs.change.paths.contains(&manifest) && !dev_only(inputs.change, &manifest) {
            causes.push(Cause::Build { path: manifest });
        }
    }
    if let Some(cause) = inputs.complete {
        causes.push(Cause::Complete {
            why: cause.to_string(),
        });
    }
    causes
}

/// Whether the manifest at `path` changed only in its dev sections, with both versions known.
fn dev_only(change: &Change, path: &str) -> bool {
    let Some(versions) = change.contents.get(path) else {
        return false;
    };
    match (&versions.before, &versions.after) {
        (Some(before), Some(after)) => matches!(
            classify_manifest(before, after),
            ManifestChange::DevOnly { .. }
        ),
        _ => false,
    }
}

/// The boundary verdict of plan D-7: the [`cheap_causes`], then, from the sources, F-3, F-4,
/// F-5, F-9 and F-10. Sources that were not read while no cheap cause holds count as F-10.
#[must_use]
pub fn verdict(inputs: &VerdictInputs<'_>) -> BoundaryVerdict {
    let mut causes = cheap_causes(inputs);
    if inputs.spec.is_some() {
        match inputs.sources {
            Some(Ok(sources)) => causes.extend(source_causes(sources)),
            Some(Err(SourceFailure::BaseUnreadable(why))) => {
                causes.push(Cause::BaseUnreadable { why: why.clone() });
            }
            Some(Err(SourceFailure::Read(why))) => causes.push(Cause::Read { why: why.clone() }),
            None if causes.is_empty() => causes.push(Cause::Read {
                why: "the sources were not read".to_string(),
            }),
            None => {}
        }
    }
    causes.sort_by_key(|cause| row_order(cause.row()));
    if causes.is_empty() {
        BoundaryVerdict::Stable
    } else {
        BoundaryVerdict::Unstable(causes)
    }
}

/// The number of a row name (`F-10` is 10), for ordering causes.
fn row_order(row: &str) -> u32 {
    row.trim_start_matches("F-").parse().unwrap_or(u32::MAX)
}

/// F-3, F-4 and F-5 from the read sources.
fn source_causes(sources: &GuardedSources) -> Vec<Cause> {
    let mut causes = Vec::new();
    for (krate, files) in &sources.crates {
        let base = api_fingerprint(&files.base);
        let head = api_fingerprint(&files.head);
        match (base, head) {
            (Ok(base), Ok(head)) if base == head => {}
            (Ok(_), Ok(_)) => causes.push(Cause::Api {
                krate: krate.clone(),
            }),
            (base, head) => {
                for (side, result) in [("base", base), ("head", head)] {
                    if let Err(error) = result {
                        causes.push(Cause::Parse { side, error });
                    }
                }
            }
        }
    }
    let why = match (&sources.digest.before, &sources.digest.after) {
        (None, _) => Some("is missing at the base"),
        (_, None) => Some("is missing at the head"),
        (Some(before), Some(after)) if before != after => Some("changed"),
        _ => None,
    };
    if let Some(why) = why {
        causes.push(Cause::Digest {
            why: why.to_string(),
        });
    }
    causes
}

/// The SHA-256 of [`api_entries`] of `files`.
///
/// # Errors
/// [`BoundaryError::Parse`] for the first file (in path order) that does not parse.
pub fn api_fingerprint(files: &BTreeMap<String, String>) -> Result<Fingerprint, BoundaryError> {
    let mut hasher = Sha256::new();
    for (path, entry) in api_entries(files)? {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(entry.as_bytes());
        hasher.update([0]);
    }
    Ok(Fingerprint(hasher.finalize().into()))
}

/// The sorted `(file path, normalized item text)` entries of plan D-2 for `files` (path to
/// source text): one per file, one per public or surface-shaping item, each prefixed with its
/// inline module path within the file.
///
/// # Errors
/// [`BoundaryError::Parse`] for the first file (in path order) that does not parse.
pub fn api_entries(
    files: &BTreeMap<String, String>,
) -> Result<Vec<(String, String)>, BoundaryError> {
    let mut entries = Vec::new();
    for (path, text) in files {
        let file = syn::parse_file(text).map_err(|error| BoundaryError::Parse {
            path: path.clone(),
            message: error.to_string(),
        })?;
        entries.push((path.clone(), "file".to_string()));
        let mut items = Vec::new();
        collect_items(&file.items, "crate", &mut items);
        entries.extend(items.into_iter().map(|item| (path.clone(), item)));
    }
    entries.sort();
    Ok(entries)
}

/// Whether `vis` is exactly `pub` (not `pub(crate)`, `pub(super)` or `pub(in …)`).
fn is_pub(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

/// Whether `attrs` hold `#[cfg(test)]`: the item exists only in the crate's own test build.
fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && matches!(&attr.meta, Meta::List(list) if list.tokens.to_string() == "test")
    })
}

/// The attributes of `item`, empty for kinds that have none.
fn attrs_of(item: &Item) -> &[syn::Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

/// Removes every `#[doc …]` and `#![doc …]` attribute (doc comments included) and every
/// meaningless trailing comma ([`drop_trailing_comma`]) from `stream`, at every depth.
fn strip_docs(stream: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        if let Some(next) = doc_attribute_end(&tokens, i) {
            i = next;
            continue;
        }
        out.push(match &tokens[i] {
            TokenTree::Group(group) => TokenTree::Group(Group::new(
                group.delimiter(),
                drop_trailing_comma(group.delimiter(), strip_docs(group.stream())),
            )),
            other => other.clone(),
        });
        i += 1;
    }
    out.into_iter().collect()
}

/// `stream`, the contents of a group delimited by `delimiter`, without a trailing comma where
/// the comma means nothing: in braces and brackets always (fields, variants, `use` trees,
/// arrays), in parentheses only after at least two elements, since `(T,)` is a one-element tuple
/// and `(T)` is `T`. `rustfmt` adds or removes such commas with the layout.
fn drop_trailing_comma(delimiter: Delimiter, stream: TokenStream) -> TokenStream {
    let mut tokens: Vec<TokenTree> = stream.into_iter().collect();
    let is_comma = |token: &TokenTree| matches!(token, TokenTree::Punct(p) if p.as_char() == ',');
    let commas = tokens.iter().filter(|token| is_comma(token)).count();
    let meaningless = match delimiter {
        Delimiter::Brace | Delimiter::Bracket => true,
        Delimiter::Parenthesis => commas >= 2,
        Delimiter::None => false,
    };
    if meaningless && tokens.last().is_some_and(is_comma) {
        tokens.pop();
    }
    tokens.into_iter().collect()
}

/// When `tokens[at..]` starts with a doc attribute/// When `tokens[at..]` starts with a doc attribute, the index just past it.
fn doc_attribute_end(tokens: &[TokenTree], at: usize) -> Option<usize> {
    let TokenTree::Punct(hash) = tokens.get(at)? else {
        return None;
    };
    if hash.as_char() != '#' {
        return None;
    }
    let mut next = at + 1;
    if matches!(tokens.get(next), Some(TokenTree::Punct(bang)) if bang.as_char() == '!') {
        next += 1;
    }
    let TokenTree::Group(group) = tokens.get(next)? else {
        return None;
    };
    let is_doc = group.delimiter() == Delimiter::Bracket
        && matches!(group.stream().into_iter().next(), Some(TokenTree::Ident(ident)) if ident == "doc");
    is_doc.then_some(next + 1)
}

/// `tokens` as normalized text: doc attributes dropped, printed by `proc_macro2`.
fn text(tokens: impl ToTokens) -> String {
    strip_docs(tokens.into_token_stream()).to_string()
}

/// The non-doc attributes of an item as one token stream.
fn attr_tokens(attrs: &[syn::Attribute]) -> TokenStream {
    let mut stream = TokenStream::new();
    for attr in attrs {
        attr.to_tokens(&mut stream);
    }
    stream
}

/// Appends the entries of `items` (inside the inline module `module`) to `out`.
fn collect_items(items: &[Item], module: &str, out: &mut Vec<String>) {
    for item in items {
        if is_cfg_test(attrs_of(item)) {
            continue;
        }
        let entry = |body: String| format!("{module} {body}");
        match item {
            Item::Fn(f) if is_pub(&f.vis) => {
                let mut stream = attr_tokens(&f.attrs);
                f.vis.to_tokens(&mut stream);
                f.sig.to_tokens(&mut stream);
                out.push(entry(text(stream)));
            }
            Item::Struct(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::Enum(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::Union(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::Const(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::Static(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::Type(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::Use(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::ExternCrate(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::TraitAlias(i) if is_pub(&i.vis) => out.push(entry(text(i))),
            Item::Trait(i) if is_pub(&i.vis) => out.push(entry(trait_text(i))),
            Item::Mod(m) => {
                let mut stream = attr_tokens(&m.attrs);
                m.vis.to_tokens(&mut stream);
                m.mod_token.to_tokens(&mut stream);
                m.ident.to_tokens(&mut stream);
                out.push(entry(text(stream)));
                if let Some((_, inner)) = &m.content {
                    collect_items(inner, &format!("{module}::{}", m.ident), out);
                }
            }
            Item::Impl(i) => out.extend(impl_texts(i).into_iter().map(entry)),
            // Every macro definition and item-level invocation counts in full: either can define
            // public items the parsed tree does not show (conservative, D-7).
            Item::Macro(i) => out.push(entry(text(i))),
            Item::ForeignMod(i) => out.push(entry(text(i))),
            Item::Verbatim(tokens) => out.push(entry(text(tokens))),
            Item::Fn(_)
            | Item::Struct(_)
            | Item::Enum(_)
            | Item::Union(_)
            | Item::Const(_)
            | Item::Static(_)
            | Item::Type(_)
            | Item::Use(_)
            | Item::ExternCrate(_)
            | Item::TraitAlias(_)
            | Item::Trait(_) => {}
            other => out.push(entry(text(other))),
        }
    }
}

/// A public trait without its default method bodies: the bodies are not API (D-2).
fn trait_text(item: &ItemTrait) -> String {
    let mut stream = attr_tokens(&item.attrs);
    item.vis.to_tokens(&mut stream);
    item.unsafety.to_tokens(&mut stream);
    item.auto_token.to_tokens(&mut stream);
    item.trait_token.to_tokens(&mut stream);
    item.ident.to_tokens(&mut stream);
    item.generics.to_tokens(&mut stream);
    item.colon_token.to_tokens(&mut stream);
    item.supertraits.to_tokens(&mut stream);
    item.generics.where_clause.to_tokens(&mut stream);
    let mut body = TokenStream::new();
    for member in &item.items {
        match member {
            TraitItem::Fn(f) => {
                attr_tokens(&f.attrs).to_tokens(&mut body);
                f.sig.to_tokens(&mut body);
            }
            other => other.to_tokens(&mut body),
        }
    }
    Group::new(Delimiter::Brace, body).to_tokens(&mut stream);
    text(stream)
}

/// The entries of one `impl` block: a trait impl is one entry (its header and every item's
/// signature), an inherent impl one entry per public item (its header and that item's
/// signature).
fn impl_texts(item: &ItemImpl) -> Vec<String> {
    let mut header = attr_tokens(&item.attrs);
    item.defaultness.to_tokens(&mut header);
    item.unsafety.to_tokens(&mut header);
    item.impl_token.to_tokens(&mut header);
    item.generics.to_tokens(&mut header);
    if let Some((bang, path, for_token)) = &item.trait_ {
        bang.to_tokens(&mut header);
        path.to_tokens(&mut header);
        for_token.to_tokens(&mut header);
    }
    item.self_ty.to_tokens(&mut header);
    item.generics.where_clause.to_tokens(&mut header);
    let header = text(header);
    let signature = |member: &ImplItem| -> String {
        match member {
            ImplItem::Fn(f) => {
                let mut stream = attr_tokens(&f.attrs);
                f.vis.to_tokens(&mut stream);
                f.sig.to_tokens(&mut stream);
                text(stream)
            }
            other => text(other),
        }
    };
    if item.trait_.is_some() {
        let members: Vec<String> = item.items.iter().map(signature).collect();
        return vec![format!("{header} {{ {} }}", members.join(" "))];
    }
    item.items
        .iter()
        .filter(|member| match member {
            ImplItem::Fn(f) => is_pub(&f.vis) && !is_cfg_test(&f.attrs),
            ImplItem::Const(c) => is_pub(&c.vis) && !is_cfg_test(&c.attrs),
            ImplItem::Type(t) => is_pub(&t.vis) && !is_cfg_test(&t.attrs),
            // A macro in an impl block can define public methods: counted (conservative).
            _ => true,
        })
        .map(|member| format!("{header} {{ {} }}", signature(member)))
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::workspace::{Package, Target, TargetId};

    fn files(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
            .collect()
    }

    fn fingerprint(text: &str) -> Fingerprint {
        api_fingerprint(&files(&[("crates/sim_a/src/lib.rs", text)]))
            .expect("invariant: the test sources parse")
    }

    fn same(a: &str, b: &str) -> bool {
        fingerprint(a) == fingerprint(b)
    }

    #[test]
    fn t1_a_body_edit_keeps_the_fingerprint_and_a_signature_edit_does_not() {
        let base = "pub fn f(x: u32) -> u32 { x + 1 }";
        assert!(same(base, "pub fn f(x: u32) -> u32 { x + 2 }"));
        assert!(!same(base, "pub fn f(x: u64) -> u32 { x as u32 }"));
        let method = "pub struct S; impl S { pub fn m(&self) -> u8 { 1 } fn p(&self) {} }";
        assert!(same(
            method,
            "pub struct S; impl S { pub fn m(&self) -> u8 { 2 } fn p(&self) { let _ = 1; } }"
        ));
        assert!(!same(
            method,
            "pub struct S; impl S { pub fn m(&self) -> u16 { 1 } fn p(&self) {} }"
        ));
    }

    #[test]
    fn t2_a_private_field_counts_and_a_private_fn_does_not() {
        let base = "pub struct S { pub a: u32 } fn helper() -> u8 { 1 }";
        assert!(!same(
            base,
            "pub struct S { pub a: u32, b: u8 } fn helper() -> u8 { 1 }"
        ));
        assert!(same(
            base,
            "pub struct S { pub a: u32 } fn helper() -> u16 { 7 }"
        ));
        assert!(!same("pub enum E { A, B }", "pub enum E { A, B, C }"));
    }

    #[test]
    fn t3_constant_initializers_count_and_docs_whitespace_and_comments_do_not() {
        let base = "/// Ticks.\npub const TICKS: u32 = 25;";
        assert!(!same(base, "/// Ticks.\npub const TICKS: u32 = 24;"));
        assert!(same(
            base,
            "/// Ticks per second.\npub const TICKS: u32 = 25;"
        ));
        assert!(same(base, "// a comment\npub   const TICKS :u32=25 ;"));
        assert!(same(
            "pub struct S {\n    /// The a.\n    pub a: u8,\n}",
            "pub struct S { /** Another doc. */ pub a: u8 }"
        ));
        assert!(same("pub enum E { A, B, }", "pub enum E { A, B }"));
        assert!(!same("pub type T = (u8,);", "pub type T = (u8);"));
        assert!(same(
            "//! Module doc.\npub fn f() {}",
            "//! Other.\npub fn f() {}"
        ));
    }

    #[test]
    fn t4_restricted_items_and_test_modules_do_not_count() {
        let base = "pub fn f() {}";
        assert!(same(base, "pub fn f() {} pub(crate) fn g() -> u8 { 1 }"));
        assert!(same(base, "pub fn f() {} pub(super) struct T;"));
        let tests = "pub fn f() {}\n#[cfg(test)]\nmod tests { #[test] fn a() {} }";
        assert!(same(
            tests,
            "pub fn f() {}\n#[cfg(test)]\nmod tests { #[test] fn b() { assert!(true); } }"
        ));
    }

    #[test]
    fn t5_trait_impls_count_but_not_their_bodies() {
        let base = "pub struct S;";
        let with_impl = "pub struct S; impl Default for S { fn default() -> Self { S } }";
        assert!(!same(base, with_impl));
        assert!(same(
            with_impl,
            "pub struct S; impl Default for S { fn default() -> Self { let s = S; s } }"
        ));
        assert!(same(
            "pub trait T { fn d(&self) -> u8 { 1 } }",
            "pub trait T { fn d(&self) -> u8 { 2 } }"
        ));
        assert!(!same(
            "pub trait T { fn d(&self) -> u8 { 1 } }",
            "pub trait T { fn d(&self) -> u16 { 1 } }"
        ));
    }

    #[test]
    fn t6_an_added_removed_or_renamed_file_changes_it() {
        let one = files(&[
            ("crates/sim_a/src/lib.rs", "mod a;"),
            ("crates/sim_a/src/a.rs", ""),
        ]);
        let renamed = files(&[
            ("crates/sim_a/src/lib.rs", "mod a;"),
            ("crates/sim_a/src/b.rs", ""),
        ]);
        let added = files(&[
            ("crates/sim_a/src/lib.rs", "mod a;"),
            ("crates/sim_a/src/a.rs", ""),
            ("crates/sim_a/src/c.rs", "fn private() {}"),
        ]);
        let base = api_fingerprint(&one).expect("invariant: parses");
        assert_ne!(base, api_fingerprint(&renamed).expect("invariant: parses"));
        assert_ne!(base, api_fingerprint(&added).expect("invariant: parses"));
        // An item moved between two inline modules of one file moves in the API too.
        assert!(!same(
            "pub mod a { pub fn f() {} } pub mod b {}",
            "pub mod a {} pub mod b { pub fn f() {} }"
        ));
    }

    #[test]
    fn t7_a_file_that_does_not_parse_is_unstable_with_f3() {
        let broken = files(&[("crates/sim_a/src/lib.rs", "pub fn f( {")]);
        let error = api_fingerprint(&broken).expect_err("invariant: the source is broken");
        let BoundaryError::Parse { path, message } = &error;
        assert_eq!(path, "crates/sim_a/src/lib.rs");
        assert_ne!(message, "");
        let mut sources = stable_sources();
        sources
            .crates
            .get_mut("sim_a")
            .expect("invariant: stable_sources has sim_a")
            .head = broken;
        let verdict = with_sources(Tier::Package, &sources);
        assert_eq!(rows(&verdict), ["F-3"]);
    }

    fn workspace() -> Workspace {
        let package = |name: &str, tests: &[&str]| {
            let mut targets = vec![Target {
                id: TargetId::lib(name),
                src_path: format!("crates/{name}/src/lib.rs"),
            }];
            targets.extend(tests.iter().map(|test| Target {
                id: TargetId::test(name, test),
                src_path: format!("crates/{name}/tests/{test}.rs"),
            }));
            Package {
                name: name.to_string(),
                version: "0.1.0".to_string(),
                dir: format!("crates/{name}"),
                dependencies: BTreeMap::new(),
                targets,
            }
        };
        let mut workspace = Workspace::default();
        for p in [
            package("sim_a", &["digest_tests"]),
            package("client_b", &["headless_tests"]),
        ] {
            workspace.packages.insert(p.name.clone(), p);
        }
        workspace
    }

    fn spec() -> BoundarySpec {
        BoundarySpec {
            guarded: vec!["sim_a".to_string()],
            pruned: vec!["client_b".to_string()],
            digest_target: TargetId::test("sim_a", "digest_tests"),
            digest_file: "crates/sim_a/tests/fixtures/digest.ron".to_string(),
        }
    }

    fn change(paths: &[&str]) -> Change {
        Change::paths_only(paths.iter().map(ToString::to_string).collect())
    }

    fn stable_sources() -> GuardedSources {
        let lib = files(&[("crates/sim_a/src/lib.rs", "pub fn f() -> u8 { 1 }")]);
        let head = files(&[("crates/sim_a/src/lib.rs", "pub fn f() -> u8 { 2 }")]);
        GuardedSources {
            crates: BTreeMap::from([("sim_a".to_string(), CrateSources { base: lib, head })]),
            digest: FileVersions {
                before: Some("digest".to_string()),
                after: Some("digest".to_string()),
            },
        }
    }

    fn with_sources(tier: Tier, sources: &GuardedSources) -> BoundaryVerdict {
        let workspace = workspace();
        let spec = spec();
        let change = change(&["crates/sim_a/src/lib.rs"]);
        let sources = Ok(sources.clone());
        verdict(&VerdictInputs {
            spec: Some(&spec),
            opted_out: false,
            tier,
            change: &change,
            workspace: &workspace,
            complete: None,
            sources: Some(&sources),
        })
    }

    fn rows(verdict: &BoundaryVerdict) -> Vec<&'static str> {
        match verdict {
            BoundaryVerdict::Stable => Vec::new(),
            BoundaryVerdict::Unstable(causes) => causes.iter().map(Cause::row).collect(),
        }
    }

    #[test]
    fn a_body_only_change_with_an_unchanged_digest_is_stable() {
        assert_eq!(
            with_sources(Tier::Package, &stable_sources()),
            BoundaryVerdict::Stable
        );
        assert_eq!(
            with_sources(Tier::Merge, &stable_sources()),
            BoundaryVerdict::Stable
        );
    }

    /// A body-only `sim_a` change with stable sources: every input of a `Stable` verdict.
    struct Case {
        workspace: Workspace,
        spec: BoundarySpec,
        change: Change,
        sources: Result<GuardedSources, SourceFailure>,
    }

    impl Case {
        fn new() -> Self {
            Self {
                workspace: workspace(),
                spec: spec(),
                change: change(&["crates/sim_a/src/lib.rs"]),
                sources: Ok(stable_sources()),
            }
        }

        fn inputs(&self) -> VerdictInputs<'_> {
            VerdictInputs {
                spec: Some(&self.spec),
                opted_out: false,
                tier: Tier::Package,
                change: &self.change,
                workspace: &self.workspace,
                complete: None,
                sources: Some(&self.sources),
            }
        }
    }

    /// The rows of the verdict of `inputs`.
    fn judge(inputs: &VerdictInputs<'_>) -> Vec<&'static str> {
        rows(&verdict(inputs))
    }

    #[test]
    fn t8_f1_and_f2_no_section_opted_out_or_a_tier_that_never_prunes() {
        let case = Case::new();
        assert_eq!(judge(&case.inputs()), Vec::<&str>::new());
        assert_eq!(
            judge(&VerdictInputs {
                spec: None,
                ..case.inputs()
            }),
            ["F-1"]
        );
        assert_eq!(
            judge(&VerdictInputs {
                opted_out: true,
                ..case.inputs()
            }),
            ["F-1"]
        );
        for tier in [Tier::Quick, Tier::Full] {
            assert_eq!(
                judge(&VerdictInputs {
                    tier,
                    ..case.inputs()
                }),
                ["F-2"]
            );
        }
    }

    #[test]
    fn t8_f4_and_f5_a_signature_change_or_a_changed_or_missing_digest() {
        let mut api = stable_sources();
        api.crates
            .get_mut("sim_a")
            .expect("invariant: stable_sources has sim_a")
            .head = files(&[("crates/sim_a/src/lib.rs", "pub fn f() -> u16 { 2 }")]);
        assert_eq!(rows(&with_sources(Tier::Package, &api)), ["F-4"]);
        for (before, after) in [(Some("a"), Some("b")), (None, Some("a")), (Some("a"), None)] {
            let mut digest = stable_sources();
            digest.digest = FileVersions {
                before: before.map(str::to_string),
                after: after.map(str::to_string),
            };
            assert_eq!(rows(&with_sources(Tier::Package, &digest)), ["F-5"]);
        }
    }

    #[test]
    fn t8_f6_and_f7_a_missing_digest_target_a_build_script_or_a_runtime_manifest_change() {
        let case = Case::new();
        let mut renamed = spec();
        renamed.digest_target = TargetId::test("sim_a", "gone_tests");
        assert_eq!(
            judge(&VerdictInputs {
                spec: Some(&renamed),
                ..case.inputs()
            }),
            ["F-6"]
        );
        let build = change(&["crates/sim_a/src/lib.rs", "crates/sim_a/build.rs"]);
        assert_eq!(
            judge(&VerdictInputs {
                change: &build,
                ..case.inputs()
            }),
            ["F-7"]
        );
        let manifest = |section: &str| {
            let mut change = change(&["crates/sim_a/Cargo.toml"]);
            let text = format!("[package]\nname = \"sim_a\"\n[{section}]\n");
            change.contents.insert(
                "crates/sim_a/Cargo.toml".to_string(),
                FileVersions {
                    before: Some(text.clone()),
                    after: Some(format!("{text}x = \"1\"\n")),
                },
            );
            change
        };
        let runtime = manifest("dependencies");
        assert_eq!(
            judge(&VerdictInputs {
                change: &runtime,
                ..case.inputs()
            }),
            ["F-7"]
        );
        let dev = manifest("dev-dependencies");
        assert_eq!(
            judge(&VerdictInputs {
                change: &dev,
                ..case.inputs()
            }),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn t8_f8_to_f10_a_complete_suite_or_sources_unread() {
        let case = Case::new();
        let complete = CompleteCause::Unmatched {
            path: "odd/file".to_string(),
        };
        assert_eq!(
            judge(&VerdictInputs {
                complete: Some(&complete),
                ..case.inputs()
            }),
            ["F-8"]
        );
        let shallow = Err(SourceFailure::BaseUnreadable(
            "unknown revision".to_string(),
        ));
        assert_eq!(
            judge(&VerdictInputs {
                sources: Some(&shallow),
                ..case.inputs()
            }),
            ["F-9"]
        );
        let io = Err(SourceFailure::Read("git cat-file failed".to_string()));
        assert_eq!(
            judge(&VerdictInputs {
                sources: Some(&io),
                ..case.inputs()
            }),
            ["F-10"]
        );
        assert_eq!(
            judge(&VerdictInputs {
                sources: None,
                ..case.inputs()
            }),
            ["F-10"]
        );
    }

    #[test]
    fn causes_are_listed_in_row_order_and_print_their_row() {
        let workspace = workspace();
        let spec = spec();
        let body = change(&["crates/sim_a/src/lib.rs"]);
        let complete = CompleteCause::Tier;
        let found = verdict(&VerdictInputs {
            spec: Some(&spec),
            opted_out: true,
            tier: Tier::Full,
            change: &body,
            workspace: &workspace,
            complete: Some(&complete),
            sources: None,
        });
        assert_eq!(rows(&found), ["F-1", "F-2", "F-8"]);
        assert!(found.to_string().starts_with("unstable: F-1: "), "{found}");
        assert_eq!(
            Cause::Api {
                krate: "sim_a".to_string()
            }
            .to_string(),
            "F-4: API of sim_a changed"
        );
    }

    #[test]
    fn only_changed_guarded_crates_are_judged() {
        let workspace = workspace();
        let spec = spec();
        let both = change(&[
            "crates/sim_a/src/lib.rs",
            "crates/client_b/src/lib.rs",
            "x.md",
        ]);
        assert_eq!(
            changed_guarded(&spec, &both, &workspace),
            BTreeSet::from(["sim_a".to_string()])
        );
        let client = change(&["crates/client_b/src/lib.rs"]);
        assert!(changed_guarded(&spec, &client, &workspace).is_empty());
    }

    #[test]
    fn the_fingerprint_prints_as_hex() {
        let text = fingerprint("pub fn f() {}").to_string();
        assert_eq!(text.len(), 64);
        assert!(text.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
