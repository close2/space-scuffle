//! How a request to Google proves who sends it: an API key, or an OAuth access token.
//!
//! # Responsibility
//! - [`VeoAuth`] is the authentication kind of [`crate::veo_client::VeoCredentials`]: an API
//!   key (`x-goog-api-key`), or an OAuth access token from an [`AccessTokenProvider`]
//!   (`Authorization: Bearer`, plus `x-goog-user-project`). Vertex AI's Interactions API, which
//!   serves Gemini Omni, refuses API keys, so OAuth is how this pipeline reaches it (plan
//!   `docs/plans/2026-11-04-phase-8-5-veo-media.md`, Amendment 3).
//! - [`AccessTokenProvider`] fetches a token lazily from a [`TokenSource`] (normally
//!   [`GcloudTokenCommand`], `gcloud auth print-access-token`), caches it, and fetches a new
//!   one once the cached one is [`TOKEN_REFRESH_AGE`] old, so that long polls and batches keep
//!   working although Google's tokens expire after about an hour.
//! - [`render_auth_config`] renders the curl configuration lines that carry the credential.
//!
//! # How it fits
//! The Veo transport ([`crate::veo_client::VeoClient`]) asks this module for the curl
//! configuration of every authenticated request and writes it to curl's standard input, so no
//! credential ever appears in a process argument list or a URL. The same transport serves the
//! Veo, Gemini Omni and image clients, so all of them work with either kind.
//!
//! # Invariants
//! - OAuth mode never sends `x-goog-api-key`: Vertex AI refuses a request that carries both.
//! - A failed or empty token command is a typed error naming the command; there is no fallback
//!   to a key.
//! - Every token the provider has handed out is redacted by [`AccessTokenProvider::redact`],
//!   and `Debug` never prints a key or a token.
//! - A credential or project id with a control character never reaches curl: a newline would
//!   end the quoted header value and start a new curl option.

use crate::error::BakerError;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Text that replaces a credential wherever it would otherwise be shown.
pub const REDACTED: &str = "[REDACTED]";

/// Age after which a cached access token is fetched again. Google's tokens from
/// `gcloud auth print-access-token` live for about an hour; refreshing at 45 minutes leaves a
/// quarter of that for the request that uses it.
pub const TOKEN_REFRESH_AGE: Duration = Duration::from_mins(45);

/// The environment variable (or `.env` entry) that selects the authentication kind.
pub const AUTH_MODE_VARIABLE: &str = "GOOGLE_AUTH_MODE";

/// The value of [`AUTH_MODE_VARIABLE`] that selects OAuth.
pub const AUTH_MODE_OAUTH: &str = "oauth";

/// The value of [`AUTH_MODE_VARIABLE`] that selects an API key, the default when it is unset.
pub const AUTH_MODE_API_KEY: &str = "api_key";

/// The environment variable that names the gcloud program in OAuth mode.
pub const GCLOUD_VARIABLE: &str = "GCLOUD";

/// The gcloud program used when [`GCLOUD_VARIABLE`] is unset: `gcloud` on `PATH`.
pub const DEFAULT_GCLOUD: &str = "gcloud";

/// Longest part of a failed token command's standard error kept in an error message.
const TOKEN_STDERR_LIMIT: usize = 600;

/// Which authentication kind [`AUTH_MODE_VARIABLE`] selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    /// An API key from `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `.env` or `tmp/api-key.txt`.
    ApiKey,
    /// An OAuth access token from the gcloud command; Vertex AI only.
    OAuth,
}

impl AuthMode {
    /// Parses the value of [`AUTH_MODE_VARIABLE`]: unset is [`AuthMode::ApiKey`],
    /// [`AUTH_MODE_OAUTH`] and [`AUTH_MODE_API_KEY`] (any case, surrounding blanks ignored)
    /// select their kind.
    ///
    /// # Errors
    /// [`BakerError::UnknownAuthMode`] for any other value: a typo must not silently fall back
    /// to the key.
    pub fn parse(value: Option<&str>) -> Result<Self, BakerError> {
        let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(Self::ApiKey);
        };
        if value.eq_ignore_ascii_case(AUTH_MODE_OAUTH) {
            Ok(Self::OAuth)
        } else if value.eq_ignore_ascii_case(AUTH_MODE_API_KEY) {
            Ok(Self::ApiKey)
        } else {
            Err(BakerError::UnknownAuthMode {
                value: value.to_string(),
            })
        }
    }
}

/// Where access tokens come from. Implementations run a command or, in tests, return
/// scripted tokens.
pub trait TokenSource: Send + Sync {
    /// A short description for messages, such as the command line; never a token.
    fn describe(&self) -> String;

    /// Fetches a fresh access token, without surrounding whitespace.
    ///
    /// # Errors
    /// A typed error that names [`Self::describe`] when no token can be obtained.
    fn fetch(&self) -> Result<String, BakerError>;
}

/// Monotonic time, injectable so that tests can age a cached token.
pub trait Clock: Send + Sync {
    /// The current instant.
    fn now(&self) -> Instant;
}

/// The process's monotonic clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// `<program> auth print-access-token`: the token of the account gcloud is logged in with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcloudTokenCommand {
    program: PathBuf,
}

impl GcloudTokenCommand {
    /// The command for gcloud at `program` (a path, or a name looked up on `PATH`).
    #[must_use]
    pub fn new(program: &Path) -> Self {
        Self {
            program: program.to_path_buf(),
        }
    }
}

impl TokenSource for GcloudTokenCommand {
    fn describe(&self) -> String {
        format!("{} auth print-access-token", self.program.display())
    }

    fn fetch(&self) -> Result<String, BakerError> {
        let output = Command::new(&self.program)
            .args(["auth", "print-access-token"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|source| BakerError::TokenCommandSpawn {
                command: self.describe(),
                source,
            })?;
        if !output.status.success() {
            let stderr: String = String::from_utf8_lossy(&output.stderr)
                .trim()
                .chars()
                .take(TOKEN_STDERR_LIMIT)
                .collect();
            return Err(BakerError::TokenCommandFailed {
                command: self.describe(),
                code: output.status.code(),
                stderr,
            });
        }
        let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if token.is_empty() {
            return Err(BakerError::TokenCommandEmpty {
                command: self.describe(),
            });
        }
        Ok(token)
    }
}

/// The cache of an [`AccessTokenProvider`].
#[derive(Default)]
struct TokenCache {
    /// The token in use and when it was fetched.
    current: Option<(String, Instant)>,
    /// Every token handed out so far, for redaction. One is added per [`TOKEN_REFRESH_AGE`],
    /// so even a day-long batch keeps only a few dozen.
    issued: Vec<String>,
}

/// A lazily fetched, cached and refreshed OAuth access token. See the module docs.
///
/// Clones share one cache, so a client and its clones fetch a token once per
/// [`TOKEN_REFRESH_AGE`]. `Debug` names the source and never a token.
#[derive(Clone)]
pub struct AccessTokenProvider {
    source: Arc<dyn TokenSource>,
    clock: Arc<dyn Clock>,
    cache: Arc<Mutex<TokenCache>>,
}

impl std::fmt::Debug for AccessTokenProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccessTokenProvider")
            .field("source", &self.source.describe())
            .field("clock", &"<clock>")
            .field("cache", &REDACTED)
            .finish()
    }
}

impl AccessTokenProvider {
    /// A provider that fetches from `source` and ages tokens by `clock`. Nothing is fetched
    /// until the first [`Self::token`].
    #[must_use]
    pub fn new(source: Arc<dyn TokenSource>, clock: Arc<dyn Clock>) -> Self {
        Self {
            source,
            clock,
            cache: Arc::new(Mutex::new(TokenCache::default())),
        }
    }

    /// A provider that runs `<program> auth print-access-token` on the system clock.
    #[must_use]
    pub fn gcloud(program: &Path) -> Self {
        Self::new(
            Arc::new(GcloudTokenCommand::new(program)),
            Arc::new(SystemClock),
        )
    }

    /// The description of the token source, for messages.
    #[must_use]
    pub fn describe(&self) -> String {
        self.source.describe()
    }

    /// The cached token, fetched first if there is none or it is [`TOKEN_REFRESH_AGE`] old.
    ///
    /// # Errors
    /// The source's error when a fetch fails, or [`BakerError::InvalidAccessToken`] when the
    /// fetched text cannot be a token (blanks or control characters inside it). A failed fetch
    /// leaves no token cached, so the next call tries again.
    pub fn token(&self) -> Result<String, BakerError> {
        // A panic while the lock was held cannot leave the cache half-written: each field is
        // replaced by a single assignment. Recovering the guard is therefore sound.
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.clock.now();
        if let Some((token, fetched)) = &cache.current {
            if now.saturating_duration_since(*fetched) < TOKEN_REFRESH_AGE {
                return Ok(token.clone());
            }
        }
        cache.current = None;
        let token = self.source.fetch()?;
        if !token.chars().all(|c| c.is_ascii_graphic()) || token.is_empty() {
            return Err(BakerError::InvalidAccessToken {
                command: self.source.describe(),
            });
        }
        if !cache.issued.contains(&token) {
            cache.issued.push(token.clone());
        }
        cache.current = Some((token.clone(), now));
        Ok(token)
    }

    /// Replaces every token this provider has handed out in `text`.
    #[must_use]
    pub fn redact(&self, text: &str) -> String {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.issued.iter().fold(text.to_string(), |text, token| {
            text.replace(token, REDACTED)
        })
    }
}

/// The authentication kind of a set of credentials.
///
/// `Debug` is implemented by hand so that neither a key nor a token can reach logs.
#[derive(Clone)]
pub enum VeoAuth {
    /// A Gemini API key (`AIza…`) or Vertex AI express-mode key (`AQ.…`), sent as
    /// `x-goog-api-key`.
    ApiKey(String),
    /// An OAuth access token, sent as `Authorization: Bearer` with `x-goog-user-project`;
    /// Vertex AI only.
    OAuth(AccessTokenProvider),
}

impl std::fmt::Debug for VeoAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ApiKey(_) => f.debug_tuple("ApiKey").field(&REDACTED).finish(),
            Self::OAuth(provider) => f.debug_tuple("OAuth").field(provider).finish(),
        }
    }
}

impl VeoAuth {
    /// Replaces the key, or every token handed out, in `text`.
    #[must_use]
    pub fn redact(&self, text: &str) -> String {
        match self {
            Self::ApiKey(key) if key.is_empty() => text.to_string(),
            Self::ApiKey(key) => text.replace(key.as_str(), REDACTED),
            Self::OAuth(provider) => provider.redact(text),
        }
    }
}

/// The first non-empty value of `name` in `.env` format `content` (`NAME=value`, optionally
/// after `export `, optionally in single or double quotes), or `None`.
#[must_use]
pub fn parse_env_var(content: &str, name: &str) -> Option<String> {
    content.lines().find_map(|line| {
        let trimmed = line.trim();
        let stripped = trimmed.strip_prefix("export ").unwrap_or(trimmed);
        let value = stripped.strip_prefix(name)?.strip_prefix('=')?;
        let clean = value.trim().trim_matches('"').trim_matches('\'').trim();
        (!clean.is_empty()).then(|| clean.to_string())
    })
}

/// Escapes `value` for a double-quoted curl configuration value.
fn quoted(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Renders the curl configuration lines that authenticate one request: `x-goog-api-key` for
/// a key; `Authorization: Bearer` and `x-goog-user-project` (and never `x-goog-api-key`) for
/// OAuth, fetching or refreshing the token as needed.
///
/// `project_id` is the Google Cloud project billed for an OAuth request; it is not used with a
/// key.
///
/// # Errors
/// [`BakerError::InvalidApiKey`] for an empty key or one with control characters,
/// [`BakerError::OAuthProjectMissing`] for OAuth without a project,
/// [`BakerError::InvalidProjectId`] for a project id with control characters, and the
/// provider's errors from [`AccessTokenProvider::token`].
pub fn render_auth_config(auth: &VeoAuth, project_id: Option<&str>) -> Result<String, BakerError> {
    match auth {
        VeoAuth::ApiKey(key) => {
            if key.is_empty() || key.chars().any(char::is_control) {
                return Err(BakerError::InvalidApiKey);
            }
            Ok(format!("header = \"x-goog-api-key: {}\"\n", quoted(key)))
        }
        VeoAuth::OAuth(provider) => {
            let project = project_id.ok_or(BakerError::OAuthProjectMissing)?;
            if project.is_empty() || project.chars().any(char::is_control) {
                return Err(BakerError::InvalidProjectId);
            }
            let token = provider.token()?;
            Ok(format!(
                "header = \"Authorization: Bearer {}\"\nheader = \"x-goog-user-project: {}\"\n",
                quoted(&token),
                quoted(project)
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Hands out `token-1`, `token-2`, … and counts the fetches.
    struct CountingSource {
        fetches: AtomicUsize,
    }

    impl TokenSource for CountingSource {
        fn describe(&self) -> String {
            "counting source".into()
        }
        fn fetch(&self) -> Result<String, BakerError> {
            let n = self.fetches.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(format!("ya29.token-{n}"))
        }
    }

    /// Returns a fixed text, for tokens that are not tokens.
    struct FixedSource(&'static str);

    impl TokenSource for FixedSource {
        fn describe(&self) -> String {
            "fixed source".into()
        }
        fn fetch(&self) -> Result<String, BakerError> {
            Ok(self.0.to_string())
        }
    }

    /// A clock that moves only when told to.
    struct ManualClock {
        now: Mutex<Instant>,
    }

    impl ManualClock {
        fn advance(&self, by: Duration) {
            let mut now = self.now.lock().unwrap();
            *now += by;
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Instant {
            *self.now.lock().unwrap()
        }
    }

    fn counting() -> (AccessTokenProvider, Arc<CountingSource>, Arc<ManualClock>) {
        let source = Arc::new(CountingSource {
            fetches: AtomicUsize::new(0),
        });
        let clock = Arc::new(ManualClock {
            now: Mutex::new(Instant::now()),
        });
        let provider = AccessTokenProvider::new(source.clone(), clock.clone());
        (provider, source, clock)
    }

    #[test]
    fn env_values_are_read_with_export_and_quotes_and_empty_ones_skipped() {
        let content =
            "GOOGLE_AUTH_MODE=\nexport GOOGLE_AUTH_MODE='oauth'\nGCLOUD=\"/opt/g cloud\"\n";
        assert_eq!(
            parse_env_var(content, "GOOGLE_AUTH_MODE").as_deref(),
            Some("oauth")
        );
        assert_eq!(
            parse_env_var(content, "GCLOUD").as_deref(),
            Some("/opt/g cloud")
        );
        assert_eq!(
            parse_env_var(content, "GOOGLE_AUTH"),
            None,
            "a prefix is not a name"
        );
        assert_eq!(parse_env_var(content, "MISSING"), None);
    }

    #[test]
    fn auth_mode_parses_the_two_kinds_and_refuses_anything_else() {
        assert_eq!(AuthMode::parse(None).unwrap(), AuthMode::ApiKey);
        assert_eq!(AuthMode::parse(Some("  ")).unwrap(), AuthMode::ApiKey);
        assert_eq!(AuthMode::parse(Some("OAuth")).unwrap(), AuthMode::OAuth);
        assert_eq!(AuthMode::parse(Some(" oauth ")).unwrap(), AuthMode::OAuth);
        assert_eq!(AuthMode::parse(Some("api_key")).unwrap(), AuthMode::ApiKey);
        assert!(matches!(
            AuthMode::parse(Some("oath")),
            Err(BakerError::UnknownAuthMode { value }) if value == "oath"
        ));
    }

    #[test]
    fn the_token_is_fetched_lazily_and_cached_until_it_is_45_minutes_old() {
        let (provider, source, clock) = counting();
        assert_eq!(source.fetches.load(Ordering::SeqCst), 0, "fetched eagerly");

        assert_eq!(provider.token().unwrap(), "ya29.token-1");
        clock.advance(Duration::from_mins(44));
        assert_eq!(provider.clone().token().unwrap(), "ya29.token-1");
        assert_eq!(source.fetches.load(Ordering::SeqCst), 1);

        clock.advance(Duration::from_mins(1));
        assert_eq!(provider.token().unwrap(), "ya29.token-2");
        assert_eq!(source.fetches.load(Ordering::SeqCst), 2);
        clock.advance(Duration::from_mins(10));
        assert_eq!(provider.token().unwrap(), "ya29.token-2");
    }

    #[test]
    fn every_token_handed_out_is_redacted_and_debug_shows_none() {
        let (provider, _, clock) = counting();
        let first = provider.token().unwrap();
        clock.advance(TOKEN_REFRESH_AGE);
        let second = provider.token().unwrap();
        let text = format!("old {first}, new {second}");
        assert_eq!(provider.redact(&text), "old [REDACTED], new [REDACTED]");

        let auth = VeoAuth::OAuth(provider);
        let debug = format!("{auth:?}");
        assert!(!debug.contains("ya29"), "{debug}");
        assert!(debug.contains("counting source"), "{debug}");
        assert_eq!(auth.redact(&text), "old [REDACTED], new [REDACTED]");

        let key = VeoAuth::ApiKey("AQ.secret".into());
        assert!(!format!("{key:?}").contains("secret"));
        assert_eq!(key.redact("x AQ.secret y"), "x [REDACTED] y");
    }

    #[test]
    fn a_token_with_blanks_or_control_characters_is_refused_and_not_cached() {
        for bad in ["ya29.a b", "ya29.a\nheader = \"x: y\"", ""] {
            let provider =
                AccessTokenProvider::new(Arc::new(FixedSource(bad)), Arc::new(SystemClock));
            assert!(
                matches!(provider.token(), Err(BakerError::InvalidAccessToken { .. })),
                "{bad:?}"
            );
            assert_eq!(provider.redact("unchanged"), "unchanged");
        }
    }

    #[test]
    fn oauth_config_sends_bearer_and_user_project_and_never_the_key_header() {
        let (provider, _, _) = counting();
        let config = render_auth_config(&VeoAuth::OAuth(provider), Some("demo-project")).unwrap();
        assert_eq!(
            config,
            "header = \"Authorization: Bearer ya29.token-1\"\nheader = \"x-goog-user-project: demo-project\"\n"
        );
        assert!(!config.contains("x-goog-api-key"));
    }

    #[test]
    fn oauth_config_needs_a_clean_project() {
        let (provider, source, _) = counting();
        let auth = VeoAuth::OAuth(provider);
        assert!(matches!(
            render_auth_config(&auth, None),
            Err(BakerError::OAuthProjectMissing)
        ));
        assert!(matches!(
            render_auth_config(&auth, Some("demo\nheader = \"x: y\"")),
            Err(BakerError::InvalidProjectId)
        ));
        assert_eq!(
            source.fetches.load(Ordering::SeqCst),
            0,
            "a refused request must not fetch a token"
        );
    }

    #[test]
    fn key_config_is_unchanged_and_refuses_control_characters() {
        let config = render_auth_config(&VeoAuth::ApiKey("AQ.k\"\\".into()), None).unwrap();
        assert_eq!(config, "header = \"x-goog-api-key: AQ.k\\\"\\\\\"\n");
        for bad in ["", "AQ.k\nurl = \"https://evil\""] {
            assert!(matches!(
                render_auth_config(&VeoAuth::ApiKey(bad.into()), None),
                Err(BakerError::InvalidApiKey)
            ));
        }
    }

    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn the_gcloud_command_is_run_with_its_arguments_and_its_output_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        let program = script(
            dir.path(),
            "gcloud",
            "[ \"$1 $2\" = 'auth print-access-token' ] || exit 9\necho '  ya29.fake-token  '",
        );
        let provider = AccessTokenProvider::gcloud(&program);
        assert_eq!(provider.token().unwrap(), "ya29.fake-token");
        assert!(provider
            .describe()
            .ends_with("gcloud auth print-access-token"));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_empty_or_missing_command_is_a_typed_error_naming_it() {
        let dir = tempfile::tempdir().unwrap();
        let failing = script(
            dir.path(),
            "gcloud-failing",
            "echo 'not logged in' >&2\nexit 1",
        );
        match GcloudTokenCommand::new(&failing).fetch() {
            Err(BakerError::TokenCommandFailed {
                command,
                code,
                stderr,
            }) => {
                assert!(command.contains("auth print-access-token"), "{command}");
                assert_eq!(code, Some(1));
                assert_eq!(stderr, "not logged in");
            }
            other => panic!("{other:?}"),
        }

        let empty = script(dir.path(), "gcloud-empty", "echo ''");
        assert!(matches!(
            GcloudTokenCommand::new(&empty).fetch(),
            Err(BakerError::TokenCommandEmpty { command }) if command.contains("gcloud")
        ));

        let missing = dir.path().join("no-such-gcloud");
        assert!(matches!(
            GcloudTokenCommand::new(&missing).fetch(),
            Err(BakerError::TokenCommandSpawn { command, .. }) if command.contains("no-such-gcloud")
        ));
    }
}
