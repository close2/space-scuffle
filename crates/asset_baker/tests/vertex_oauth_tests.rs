//! Behavioural tests of OAuth access tokens for Vertex AI (plan
//! `docs/plans/2026-11-04-phase-8-5-veo-media.md`, Amendment 3).
//!
//! Credentials are resolved from a temporary `.env` with `GOOGLE_AUTH_MODE=oauth`, the token
//! comes from a fake gcloud (a shell script in a temporary directory), and every request goes
//! through [`common::CurlShim`] to a loopback [`common::FakeServer`]. No test can reach Google.

#![cfg(unix)]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use asset_baker::ledger::ApiMode;
use asset_baker::veo_client::resolve_credentials_from;
use asset_baker::{OmniClient, VeoClient, VideoService, DEFAULT_OMNI_MODEL};
use common::cli::{baker, text};
use common::{CurlShim, FakeServer, ReceivedRequest, Reply};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

mod common;

/// The fake access token. It must never appear in argv, stdout or stderr.
const FAKE_TOKEN: &str = "ya29.FAKE-oauth-leak-probe-5d1c8e7a20b9f364-not-a-credential";

/// A key that is present in `.env` but must not be sent in OAuth mode.
const UNUSED_KEY: &str = "AQ.FAKE-oauth-unused-key-91e4b07c2d5a8f36";

const PROJECT: &str = "oauth-fixture-project";

/// A fake gcloud that prints [`FAKE_TOKEN`] for `auth print-access-token` and logs each call.
struct FakeGcloud {
    dir: tempfile::TempDir,
    program: PathBuf,
}

impl FakeGcloud {
    fn new(body: &str) -> Self {
        let dir = tempfile::tempdir().expect("gcloud dir");
        let program = dir.path().join("gcloud");
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> '{log}'\n{body}\n",
            log = dir.path().join("calls.log").display()
        );
        std::fs::write(&program, script).expect("write fake gcloud");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("mark fake gcloud executable");
        Self { dir, program }
    }

    fn printing_the_token() -> Self {
        Self::new(&format!("echo '{FAKE_TOKEN}'"))
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

/// Writes `inner/.env` selecting OAuth for `gcloud` under `root` and returns `inner`. The
/// `.env` also holds a key, which OAuth mode must ignore.
fn oauth_credentials(root: &Path, gcloud: &FakeGcloud) -> PathBuf {
    let inner = root.join("oauth-credentials").join("inner");
    std::fs::create_dir_all(&inner).expect("credentials dir");
    std::fs::write(
        inner.join(".env"),
        format!(
            "GOOGLE_API_KEY={UNUSED_KEY}\nGOOGLE_AUTH_MODE=oauth\nGOOGLE_CLOUD_PROJECT={PROJECT}\nGCLOUD={}\n",
            gcloud.program.display()
        ),
    )
    .expect("env");
    inner
}

/// The Omni service's answers to the preflight's probes: the model exists, the missing
/// interaction is missing, and the empty create is refused for its body.
fn omni_service(request: &ReceivedRequest, _: usize) -> Reply {
    if request.method == "POST" {
        Reply::status(
            400,
            r#"{"error":{"code":400,"message":"Provide a 'agent', or 'model' parameter.","status":"INVALID_ARGUMENT"}}"#,
        )
    } else if request.path.contains("/interactions/") {
        Reply::status(
            404,
            r#"{"error":{"code":404,"message":"not found","status":"NOT_FOUND"}}"#,
        )
    } else {
        Reply::json(r#"{"name":"publishers/google/models/gemini-omni-1.2-flash"}"#)
    }
}

fn assert_authenticated_by_token(request: &ReceivedRequest) {
    assert!(
        request.header_contains(&format!("authorization: bearer {FAKE_TOKEN}")),
        "{request:?}"
    );
    assert!(
        request.header_contains(&format!("x-goog-user-project: {PROJECT}")),
        "{request:?}"
    );
    assert!(!request.header_contains("x-goog-api-key"), "{request:?}");
}

#[test]
fn an_omni_client_from_oauth_credentials_sends_the_token_and_never_the_key() {
    let gcloud = FakeGcloud::printing_the_token();
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = resolve_credentials_from(|_| None, &oauth_credentials(dir.path(), &gcloud))
        .expect("OAuth credentials");
    assert!(credentials.is_oauth());
    assert_eq!(credentials.api_key(), None);
    assert!(gcloud.calls().is_empty(), "the token is fetched lazily");

    let server = FakeServer::start(omni_service);
    let shim = CurlShim::new(&server);
    let transport = VeoClient::with_credentials(credentials).with_curl_path(shim.path());
    assert!(transport.is_vertex_ai());
    let client = OmniClient::new(transport.clone(), DEFAULT_OMNI_MODEL).expect("OAuth is Vertex");
    assert_eq!(client.mode(), ApiMode::VertexOAuth);
    assert_eq!(
        client.interactions_url().expect("project"),
        format!(
            "https://aiplatform.googleapis.com/v1beta1/projects/{PROJECT}/locations/global/interactions"
        )
    );
    assert_eq!(
        client.model_url().expect("project"),
        format!(
            "https://aiplatform.googleapis.com/v1/publishers/google/models/{DEFAULT_OMNI_MODEL}"
        ),
        "OAuth reads the project-less publisher model"
    );
    assert_eq!(
        transport.curl_auth_config().expect("config"),
        format!(
            "header = \"Authorization: Bearer {FAKE_TOKEN}\"\nheader = \"x-goog-user-project: {PROJECT}\"\n"
        )
    );

    let report = client.preflight().expect("preflight");

    assert!(report.interactions_reachable(), "{report:?}");
    assert_eq!(
        report.express_model, None,
        "no project-less probe in OAuth mode"
    );
    assert_eq!(report.express_interactions, None);
    let requests = server.requests();
    let seen: Vec<(&str, &str)> = requests
        .iter()
        .map(|r| (r.method.as_str(), r.path.as_str()))
        .collect();
    let root = format!("/aiplatform.googleapis.com/v1beta1/projects/{PROJECT}/locations/global");
    assert_eq!(
        seen,
        [
            (
                "GET",
                format!(
                    "/aiplatform.googleapis.com/v1/publishers/google/models/{DEFAULT_OMNI_MODEL}"
                )
                .as_str()
            ),
            (
                "GET",
                format!("{root}/interactions/preflight-no-such-interaction").as_str()
            ),
            ("POST", format!("{root}/interactions").as_str()),
        ]
    );
    requests.iter().for_each(assert_authenticated_by_token);
    assert!(!shim.argv().contains(FAKE_TOKEN), "token in curl argv");
    assert!(!shim.stdin().contains("x-goog-api-key"));
    assert!(!shim.stdin().contains(UNUSED_KEY));
    assert_eq!(
        gcloud.calls(),
        ["auth print-access-token"],
        "one cached token serves every request"
    );
    assert_eq!(
        transport.redact(&format!("echo {FAKE_TOKEN}")),
        "echo [REDACTED]"
    );
    assert!(!format!("{transport:?}").contains(FAKE_TOKEN));
}

#[test]
fn the_preflight_command_reports_oauth_mode_and_the_reachable_interactions_api() {
    let gcloud = FakeGcloud::printing_the_token();
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = oauth_credentials(dir.path(), &gcloud);
    let server = FakeServer::start(omni_service);
    let shim = CurlShim::new(&server);

    let output = baker()
        .args(["veo-preflight", "--model", DEFAULT_OMNI_MODEL])
        .arg("--credentials-dir")
        .arg(&credentials)
        .arg("--curl-path")
        .arg(shim.path())
        .output()
        .expect("run baker");

    assert!(output.status.success(), "{}", text(&output));
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(
        out.contains("Mode: Vertex AI (OAuth) (global endpoint)"),
        "{out}"
    );
    assert!(out.contains("Model resource: HTTP 200"), "{out}");
    assert!(out.contains("Interactions API: HTTP 404"), "{out}");
    assert!(
        out.contains("Model resource, project-less path: not applicable"),
        "{out}"
    );
    assert!(
        out.contains("Interactions API reachable with these credentials: yes"),
        "{out}"
    );
    assert!(!text(&output).contains(FAKE_TOKEN), "{}", text(&output));
    server
        .requests()
        .iter()
        .for_each(assert_authenticated_by_token);
}

#[test]
fn a_failing_token_command_stops_the_preflight_before_any_request() {
    let gcloud =
        FakeGcloud::new("echo 'You do not currently have an active account selected.' >&2\nexit 1");
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = oauth_credentials(dir.path(), &gcloud);
    let server = FakeServer::start(omni_service);
    let shim = CurlShim::new(&server);

    let output = baker()
        .args(["veo-preflight", "--model", DEFAULT_OMNI_MODEL])
        .arg("--credentials-dir")
        .arg(&credentials)
        .arg("--curl-path")
        .arg(shim.path())
        .output()
        .expect("run baker");

    assert!(!output.status.success(), "{}", text(&output));
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(err.contains("auth print-access-token"), "{err}");
    assert!(
        err.contains("no active account") || err.contains("active account"),
        "{err}"
    );
    assert!(server.requests().is_empty(), "no request without a token");
    assert!(!shim.stdin().contains(UNUSED_KEY), "no fallback to the key");
}

#[test]
fn oauth_mode_without_a_project_is_a_typed_error_and_api_key_mode_is_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("workspace");
    std::fs::create_dir_all(&root).expect("root");
    std::fs::write(root.join(".env"), format!("GOOGLE_API_KEY={UNUSED_KEY}\n")).expect("env");

    let oauth = |name: &str| (name == "GOOGLE_AUTH_MODE").then(|| "oauth".to_string());
    assert!(matches!(
        resolve_credentials_from(oauth, &root),
        Err(asset_baker::BakerError::OAuthProjectMissing)
    ));

    let with_project = |name: &str| match name {
        "GOOGLE_AUTH_MODE" => Some("oauth".to_string()),
        "GOOGLE_CLOUD_PROJECT" => Some(PROJECT.to_string()),
        _ => None,
    };
    let credentials = resolve_credentials_from(with_project, &root).expect("no key needed");
    assert!(credentials.is_oauth());
    assert_eq!(credentials.project_id.as_deref(), Some(PROJECT));

    let typo = |name: &str| (name == "GOOGLE_AUTH_MODE").then(|| "oath".to_string());
    assert!(matches!(
        resolve_credentials_from(typo, &root),
        Err(asset_baker::BakerError::UnknownAuthMode { .. })
    ));

    std::fs::write(
        root.join(".env"),
        format!("GOOGLE_API_KEY={UNUSED_KEY}\nGOOGLE_CLOUD_PROJECT={PROJECT}\n"),
    )
    .expect("env");
    let key_mode = resolve_credentials_from(|_| None, &root).expect("key credentials");
    assert!(!key_mode.is_oauth());
    assert_eq!(key_mode.api_key(), Some(UNUSED_KEY));
    assert_eq!(
        VeoClient::with_credentials(key_mode).mode(),
        ApiMode::VertexExpress
    );
}
