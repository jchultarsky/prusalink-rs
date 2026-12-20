//! Integration tests against a mock PrusaLink server.

use prusalink::models::{FileKind, StorageKind, TransferKind};
use prusalink::{Auth, Error, JobState, PrinterState, PrusaLink, UploadOptions};
use wiremock::matchers::{body_bytes, header, header_exists, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {path}: {e}"))
}

fn json(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(fixture(name), "application/json")
}

async fn setup() -> (MockServer, PrusaLink) {
    let server = MockServer::start().await;
    let client = PrusaLink::new(server.uri(), Auth::api_key("test-key")).unwrap();
    (server, client)
}

#[tokio::test]
async fn version_and_info() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/version"))
        .and(header("X-Api-Key", "test-key"))
        .respond_with(json("version.json"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/info"))
        .respond_with(json("info.json"))
        .mount(&server)
        .await;

    let version = client.version().await.unwrap();
    assert_eq!(version.api, "2.0.0");
    assert!(version.capabilities.upload_by_put);

    let info = client.info().await.unwrap();
    assert_eq!(info.name.as_deref(), Some("Workshop MK4S"));
    assert_eq!(info.nozzle_diameter, Some(0.4));
    assert_eq!(info.mmu, Some(false));
}

#[tokio::test]
async fn status_while_printing() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .respond_with(json("status_printing.json"))
        .mount(&server)
        .await;

    let status = client.status().await.unwrap();
    assert_eq!(status.printer.state, PrinterState::Printing);
    assert!(status.printer.state.has_active_job());
    assert_eq!(status.printer.temp_nozzle, Some(214.8));
    let job = status.job.unwrap();
    assert_eq!(job.id, Some(271));
    assert_eq!(job.progress, Some(42.0));
    assert_eq!(status.storage.unwrap().name, "usb");
}

#[tokio::test]
async fn status_idle_ignores_unknown_fields() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .respond_with(json("status_idle.json"))
        .mount(&server)
        .await;

    let status = client.status().await.unwrap();
    assert_eq!(status.printer.state, PrinterState::Idle);
    assert!(status.printer.state.can_start_print());
    assert!(status.job.is_none());
}

#[tokio::test]
async fn unknown_printer_state_does_not_break_decoding() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"printer":{"state":"WARMING_UP_THE_FLUX_CAPACITOR"}}"#,
            "application/json",
        ))
        .mount(&server)
        .await;

    let status = client.status().await.unwrap();
    assert_eq!(status.printer.state, PrinterState::Unknown);
}

#[tokio::test]
async fn job_present_and_absent() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/job"))
        .respond_with(json("job.json"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/job"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    let job = client.job().await.unwrap().expect("a job");
    assert_eq!(job.id, 271);
    assert_eq!(job.state, JobState::Printing);
    assert_eq!(
        job.display_name(),
        Some("3DBenchy_0.4n_0.2mm_PLA_MK4S_1h2m.bgcode")
    );
    let meta = job.file.unwrap().meta.unwrap();
    assert_eq!(meta.filament_used_g, Some(12.85));
    assert_eq!(meta.printer_model.as_deref(), Some("MK4S"));
    assert!(meta.extra.contains_key("support_material"));

    assert!(client.job().await.unwrap().is_none());
}

#[tokio::test]
async fn job_control_endpoints() {
    let (server, client) = setup().await;
    for action in ["pause", "resume", "continue"] {
        Mock::given(method("PUT"))
            .and(path(format!("/api/v1/job/271/{action}")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
    }
    Mock::given(method("DELETE"))
        .and(path("/api/v1/job/271"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    client.pause_job(271).await.unwrap();
    client.resume_job(271).await.unwrap();
    client.continue_job(271).await.unwrap();
    client.stop_job(271).await.unwrap();
}

#[tokio::test]
async fn conflict_error_carries_details() {
    let (server, client) = setup().await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/job/1/pause"))
        .respond_with(ResponseTemplate::new(409).set_body_raw(
            r#"{"title":"Conflict","text":"Job is not printing"}"#,
            "application/json",
        ))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/job/2/pause"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Not Found"))
        .mount(&server)
        .await;

    let err = client.pause_job(1).await.unwrap_err();
    assert!(err.is_conflict(), "{err:?}");
    match err {
        Error::Api {
            status: 409,
            details: Some(d),
            ..
        } => assert_eq!(d.text, "Job is not printing"),
        other => panic!("unexpected error {other:?}"),
    }

    let err = client.pause_job(2).await.unwrap_err();
    assert!(err.is_not_found());
    assert_eq!(err.to_string(), "printer returned HTTP 404: Not Found");
}

#[tokio::test]
async fn storage_and_file_listing() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/storage"))
        .respond_with(json("storage.json"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/files/usb"))
        .and(header("Accept", "application/json"))
        .respond_with(json("files_usb.json"))
        .mount(&server)
        .await;

    let storages = client.storage().await.unwrap();
    assert_eq!(storages.len(), 2);
    assert_eq!(storages[0].kind, StorageKind::Usb);
    assert_eq!(storages[1].kind, StorageKind::Unknown);

    let root = client.file("/usb/", "/").await.unwrap();
    assert!(root.is_folder());
    assert_eq!(root.children.len(), 2);
    assert_eq!(root.children[0].kind, FileKind::PrintFile);
    assert_eq!(root.children[1].display_name(), "Parts");
}

#[tokio::test]
async fn file_state_via_head() {
    let (server, client) = setup().await;
    Mock::given(method("HEAD"))
        .and(path("/api/v1/files/usb/BENCHY~1.BGC"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Read-Only", "false")
                .insert_header("Currently-Printed", "true"),
        )
        .mount(&server)
        .await;
    Mock::given(method("HEAD"))
        .and(path("/api/v1/files/usb/missing.gcode"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let state = client
        .file_state("usb", "BENCHY~1.BGC")
        .await
        .unwrap()
        .unwrap();
    assert!(!state.read_only);
    assert!(state.currently_printed);
    assert!(
        client
            .file_state("usb", "missing.gcode")
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn upload_sends_body_and_flags() {
    let (server, client) = setup().await;
    let gcode = b"G28\nG1 X10 Y10\n".to_vec();
    Mock::given(method("PUT"))
        .and(path("/api/v1/files/usb/parts/cube%20v2.gcode"))
        .and(header("Content-Type", "application/octet-stream"))
        .and(header("Print-After-Upload", "?1"))
        .and(header("Overwrite", "?0"))
        .and(body_bytes(gcode.clone()))
        .respond_with(ResponseTemplate::new(201))
        .expect(1)
        .mount(&server)
        .await;

    client
        .upload(
            "usb",
            "parts/cube v2.gcode",
            gcode,
            UploadOptions::new().print_after_upload(true),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn start_print_and_delete() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/files/usb/BENCHY~1.BGC"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/files/usb/PARTS"))
        .and(header("Force", "?1"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    client.start_print("usb", "BENCHY~1.BGC").await.unwrap();
    client.delete("usb", "PARTS", true).await.unwrap();
}

#[tokio::test]
async fn transfer_with_string_size() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/transfer"))
        .respond_with(json("transfer.json"))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/transfer/72855542"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let transfer = client.transfer().await.unwrap().unwrap();
    assert_eq!(transfer.kind, TransferKind::FromClient);
    assert_eq!(transfer.size, Some(239_314));
    client.stop_transfer(transfer.id.unwrap()).await.unwrap();
}

#[tokio::test]
async fn cameras_and_snapshots() {
    let (server, client) = setup().await;
    let png: &[u8] = b"\x89PNG\r\n\x1a\nfake";
    Mock::given(method("GET"))
        .and(path("/api/v1/cameras"))
        .respond_with(json("cameras.json"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/cameras/snap"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(png, "image/png"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/cameras/Ba1kmCbifTa8X/snap"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    let cameras = client.cameras().await.unwrap();
    assert_eq!(cameras[0].camera_id, "Ba1kmCbifTa8X");
    assert!(cameras[0].connected);

    assert_eq!(client.snapshot().await.unwrap().unwrap().as_ref(), png);
    assert!(
        client
            .camera_snapshot("Ba1kmCbifTa8X")
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn download_ref_resolves_relative_links() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/thumb/l/usb/BENCHY~1.BGC"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"png-bytes".to_vec()))
        .mount(&server)
        .await;

    let bytes = client
        .download_ref("/thumb/l/usb/BENCHY~1.BGC")
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), b"png-bytes");
}

#[tokio::test]
async fn decode_error_keeps_body() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/info"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>not json</html>"))
        .mount(&server)
        .await;

    match client.info().await.unwrap_err() {
        Error::Decode { body, .. } => assert_eq!(body, "<html>not json</html>"),
        other => panic!("unexpected error {other:?}"),
    }
}

#[tokio::test]
async fn api_key_rejected() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/version"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;

    assert!(matches!(
        client.version().await.unwrap_err(),
        Error::Unauthorized
    ));
}

// ----- digest auth ------------------------------------------------------------------

const REALM: &str = "Printer API";
const NONCE: &str = "dcd98b7102dd2f0e8b11d0f600bfb0c093";

/// Verifies the `Authorization` header the way a real server would: recompute the
/// digest from the known password and compare.
fn digest_is_valid(req: &Request, password: &str) -> bool {
    let Some(value) = req
        .headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Ok(mut answer) = digest_auth::AuthorizationHeader::parse(value) else {
        return false;
    };
    let sent = answer.response.clone();
    let uri = answer.uri.clone();
    let context = digest_auth::AuthContext::new_with_method(
        answer.username.clone(),
        password,
        uri,
        Option::<&[u8]>::None,
        digest_auth::HttpMethod(req.method.as_str().to_owned().into()),
    );
    answer.digest(&context);
    answer.realm == REALM && answer.nonce == NONCE && answer.response == sent
}

async fn digest_server(password: &'static str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/status"))
        .and(header_exists("authorization"))
        .and(move |req: &Request| digest_is_valid(req, password))
        .respond_with(json("status_idle.json"))
        .named("valid digest")
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(401).insert_header(
            "WWW-Authenticate",
            format!(r#"Digest realm="{REALM}", nonce="{NONCE}", qop="auth""#).as_str(),
        ))
        .named("challenge")
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn digest_auth_handshake_and_reuse() {
    let server = digest_server("s3cret").await;
    let client = PrusaLink::new(server.uri(), Auth::digest("maker", "s3cret")).unwrap();

    // First call: 401 challenge, then authenticated retry.
    client.status().await.unwrap();
    // Second call: the cached challenge is used pre-emptively, no extra 401.
    client.status().await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let statuses_without_auth = requests
        .iter()
        .filter(|r| !r.headers.contains_key("authorization"))
        .count();
    assert_eq!(requests.len(), 3, "challenge + 2 authenticated requests");
    assert_eq!(statuses_without_auth, 1);
}

#[tokio::test]
async fn digest_auth_wrong_password() {
    let server = digest_server("s3cret").await;
    let client = PrusaLink::new(server.uri(), Auth::digest("maker", "wrong")).unwrap();

    assert!(matches!(
        client.status().await.unwrap_err(),
        Error::Unauthorized
    ));
}

#[tokio::test]
async fn connection_refused_gives_actionable_message() {
    // Bind then drop a listener to get a local port that is (almost certainly) closed.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let client = PrusaLink::new(format!("http://127.0.0.1:{port}"), Auth::None).unwrap();

    let err = client.version().await.unwrap_err();
    assert!(matches!(err, Error::Transport(_)), "{err:?}");
    let msg = err.to_string();
    assert!(
        msg.contains("could not connect to http://127.0.0.1:"),
        "{msg}"
    );
    assert!(msg.contains("PrusaLink is enabled"), "{msg}");
}

#[tokio::test]
async fn unauthorized_message_points_to_printer_menu() {
    assert!(
        Error::Unauthorized
            .to_string()
            .contains("Settings > Network > PrusaLink")
    );
}
