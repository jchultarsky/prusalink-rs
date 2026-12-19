//! Responses captured from a MINI+ running Buddy firmware 9.2.0, where they differ
//! from the published API spec.

use prusalink::{Auth, Error, PrusaLink};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn serve(verb: &str, at: &str, response: ResponseTemplate) -> (MockServer, PrusaLink) {
    let server = MockServer::start().await;
    Mock::given(method(verb))
        .and(path(at))
        .respond_with(response)
        .mount(&server)
        .await;
    let client = PrusaLink::new(server.uri(), Auth::None).unwrap();
    (server, client)
}

fn body(json: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(json, "application/json")
}

#[tokio::test]
async fn version_reports_server() {
    let (_server, client) = serve(
        "GET",
        "/api/version",
        body(
            r#"{"api":"2.0.0","server":"2.1.2","nozzle_diameter":0.40,"text":"PrusaLink","hostname":"prusa-mini","firmware":"9.2.0+17496","printer":"2.1.0","capabilities":{"upload-by-put":true}}"#,
        ),
    )
    .await;
    let version = client.version().await.unwrap();
    assert_eq!(version.server.as_deref(), Some("2.1.2"));
    assert_eq!(version.version, None);
}

#[tokio::test]
async fn files_use_short_read_only_key() {
    // Captured with `"ro":false` throughout; the child is flipped to `true` here.
    let (_server, client) = serve(
        "GET",
        "/api/v1/files/usb",
        body(
            r#"{"type":"FOLDER","ro":false,"name":"usb","children":[{"name":"BOX_04~1.BGC","ro":true,"type":"PRINT_FILE","m_timestamp":1796842268,"refs":{"icon":"/thumb/s/usb/BOX_04~1.BGC","thumbnail":"/thumb/l/usb/BOX_04~1.BGC","download":"/usb/BOX_04~1.BGC"},"display_name":"Box.bgcode"}]}"#,
        ),
    )
    .await;
    let root = client.file("usb", "/").await.unwrap();
    assert!(!root.read_only);
    assert!(root.children[0].read_only);
    assert_eq!(root.children[0].size, None);
}

#[tokio::test]
async fn file_state_uses_currently_printing_header() {
    let (_server, client) = serve(
        "HEAD",
        "/api/v1/files/usb/BOX_04~1.BGC",
        ResponseTemplate::new(200)
            .insert_header("Read-Only", "false")
            .insert_header("Currently-Printing", "true"),
    )
    .await;
    let state = client.file_state("usb", "BOX_04~1.BGC").await.unwrap();
    assert!(state.unwrap().currently_printed);
}

#[tokio::test]
async fn error_body_uses_message_key() {
    let (_server, client) = serve(
        "GET",
        "/api/v1/files/usb/NOPE.GCO",
        ResponseTemplate::new(404).set_body_raw(
            r#"{"title": "404: Not Found","message":""}"#,
            "application/json",
        ),
    )
    .await;
    let err = client.file("usb", "NOPE.GCO").await.unwrap_err();
    assert!(err.is_not_found());
    assert_eq!(err.to_string(), "printer returned HTTP 404: 404: Not Found");
    let Error::Api { details, .. } = err else {
        panic!("expected an API error");
    };
    assert_eq!(details.unwrap().title, "404: Not Found");
}
