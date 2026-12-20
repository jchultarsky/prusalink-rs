//! The [`PrusaLink`] client and its builder.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use url::Url;

use crate::auth::{Auth, DigestState};
use crate::error::{ApiErrorBody, Error, Result};
use crate::models::{
    Camera, CameraList, FileEntry, FileState, Job, PrinterInfo, Status, Storage, StorageList,
    Transfer, Version,
};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_UPLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const USER_AGENT: &str = concat!(env!("CARGO_PKG_NAME"), "-rs/", env!("CARGO_PKG_VERSION"));

/// Async client for one printer's PrusaLink API.
///
/// The client is cheap to [`Clone`]: clones share the HTTP connection pool and the
/// cached digest challenge, so create one per printer and pass clones around.
///
/// # Example
///
/// ```no_run
/// use prusalink::{Auth, PrusaLink};
///
/// # async fn run() -> prusalink::Result<()> {
/// let printer = PrusaLink::new("http://192.168.1.50", Auth::digest("maker", "password"))?;
///
/// let status = printer.status().await?;
/// println!("{} — nozzle {:?} °C", status.printer.state, status.printer.temp_nozzle);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct PrusaLink {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    http: reqwest::Client,
    base: Url,
    auth: Auth,
    digest: DigestState,
}

/// Builder for [`PrusaLink`], created with [`PrusaLink::builder`].
#[derive(Debug)]
#[must_use = "a builder does nothing until .build() is called"]
pub struct PrusaLinkBuilder {
    base_url: String,
    auth: Auth,
    timeout: Duration,
    connect_timeout: Duration,
    user_agent: Option<String>,
    client: Option<reqwest::Client>,
}

impl PrusaLinkBuilder {
    /// Set the authentication scheme. Defaults to [`Auth::None`].
    pub fn auth(mut self, auth: Auth) -> Self {
        self.auth = auth;
        self
    }

    /// Shorthand for `.auth(Auth::digest(username, password))`.
    pub fn digest(self, username: impl Into<String>, password: impl Into<String>) -> Self {
        self.auth(Auth::digest(username, password))
    }

    /// Shorthand for `.auth(Auth::api_key(key))`.
    pub fn api_key(self, key: impl Into<String>) -> Self {
        self.auth(Auth::api_key(key))
    }

    /// Total time allowed for each request (default 30 s). Uploads use
    /// [`UploadOptions::timeout`] instead.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Time allowed to establish the TCP connection (default 10 s).
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Override the `User-Agent` header (default `prusalink-rs/<version>`).
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = Some(user_agent.into());
        self
    }

    /// Use a pre-configured [`reqwest::Client`] (proxies, custom TLS roots, ...).
    ///
    /// When set, [`timeout`](Self::timeout), [`connect_timeout`](Self::connect_timeout)
    /// and [`user_agent`](Self::user_agent) are ignored; configure them on your client.
    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.client = Some(client);
        self
    }

    /// Build the client.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidUrl`] if the base URL cannot be parsed, and
    /// [`Error::Transport`] if the HTTP client cannot be created.
    pub fn build(self) -> Result<PrusaLink> {
        let base = parse_base_url(&self.base_url)?;
        let http = match self.client {
            Some(client) => client,
            None => reqwest::Client::builder()
                .timeout(self.timeout)
                .connect_timeout(self.connect_timeout)
                .user_agent(self.user_agent.unwrap_or_else(|| USER_AGENT.to_owned()))
                .build()?,
        };
        Ok(PrusaLink {
            inner: Arc::new(Inner {
                http,
                base,
                auth: self.auth,
                digest: DigestState::default(),
            }),
        })
    }
}

/// Options for [`PrusaLink::upload`].
#[derive(Debug, Clone)]
#[must_use]
pub struct UploadOptions {
    print_after_upload: bool,
    overwrite: bool,
    timeout: Duration,
}

impl Default for UploadOptions {
    fn default() -> Self {
        Self {
            print_after_upload: false,
            overwrite: false,
            timeout: DEFAULT_UPLOAD_TIMEOUT,
        }
    }
}

impl UploadOptions {
    /// Default options: don't print, don't overwrite, 30 minute timeout.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start printing as soon as the upload finishes.
    pub fn print_after_upload(mut self, yes: bool) -> Self {
        self.print_after_upload = yes;
        self
    }

    /// Replace an existing file with the same name instead of failing with HTTP 409.
    pub fn overwrite(mut self, yes: bool) -> Self {
        self.overwrite = yes;
        self
    }

    /// Total time allowed for the upload (default 30 minutes).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl PrusaLink {
    /// Create a client with default settings.
    ///
    /// `base_url` is the printer's address, e.g. `"http://192.168.1.50"`. A bare host
    /// such as `"192.168.1.50"` or `"prusa-mk4.local"` is accepted and treated as `http://`.
    ///
    /// # Errors
    ///
    /// See [`PrusaLinkBuilder::build`].
    pub fn new(base_url: impl Into<String>, auth: Auth) -> Result<Self> {
        Self::builder(base_url).auth(auth).build()
    }

    /// Start building a client with custom settings.
    pub fn builder(base_url: impl Into<String>) -> PrusaLinkBuilder {
        PrusaLinkBuilder {
            base_url: base_url.into(),
            auth: Auth::None,
            timeout: DEFAULT_TIMEOUT,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            user_agent: None,
            client: None,
        }
    }

    /// The normalized base URL requests are sent to.
    pub fn base_url(&self) -> &Url {
        &self.inner.base
    }

    // ----- printer --------------------------------------------------------------------

    /// Firmware and API versions (`GET /api/version`). A cheap connectivity and auth check.
    pub async fn version(&self) -> Result<Version> {
        self.get_json(&["api", "version"]).await
    }

    /// Static printer information: name, serial, nozzle size (`GET /api/v1/info`).
    pub async fn info(&self) -> Result<PrinterInfo> {
        self.get_json(&["api", "v1", "info"]).await
    }

    /// Live telemetry: state, temperatures, job progress (`GET /api/v1/status`).
    pub async fn status(&self) -> Result<Status> {
        self.get_json(&["api", "v1", "status"]).await
    }

    // ----- jobs -----------------------------------------------------------------------

    /// The current job, or `None` when the printer has no job (`GET /api/v1/job`).
    pub async fn job(&self) -> Result<Option<Job>> {
        self.get_optional_json(&["api", "v1", "job"]).await
    }

    /// Pause the job with the given id (`PUT /api/v1/job/{id}/pause`).
    ///
    /// Fails with HTTP 409 ([`Error::is_conflict`]) if the job is not printing.
    pub async fn pause_job(&self, id: u64) -> Result<()> {
        self.job_action(id, Some("pause"), Method::PUT).await
    }

    /// Resume a paused job (`PUT /api/v1/job/{id}/resume`).
    pub async fn resume_job(&self, id: u64) -> Result<()> {
        self.job_action(id, Some("resume"), Method::PUT).await
    }

    /// Continue a job that waits after a timelapse capture (`PUT /api/v1/job/{id}/continue`).
    pub async fn continue_job(&self, id: u64) -> Result<()> {
        self.job_action(id, Some("continue"), Method::PUT).await
    }

    /// Stop (cancel) the job (`DELETE /api/v1/job/{id}`). This cannot be undone.
    pub async fn stop_job(&self, id: u64) -> Result<()> {
        self.job_action(id, None, Method::DELETE).await
    }

    async fn job_action(&self, id: u64, action: Option<&str>, method: Method) -> Result<()> {
        let id = id.to_string();
        let mut segments = vec!["api", "v1", "job", id.as_str()];
        segments.extend(action);
        let url = self.url(&segments);
        let resp = self.send(method, url, |r| r).await?;
        check(resp).await.map(drop)
    }

    // ----- storage & files ------------------------------------------------------------

    /// All storages (USB, SD card, local) with free space (`GET /api/v1/storage`).
    pub async fn storage(&self) -> Result<Vec<Storage>> {
        let list: StorageList = self.get_json(&["api", "v1", "storage"]).await?;
        Ok(list.storage_list)
    }

    /// Metadata for a file, or a folder listing with its direct children
    /// (`GET /api/v1/files/{storage}/{path}`).
    ///
    /// `storage` is a storage path such as `"usb"` or `"/usb"` (see [`Storage::path`]).
    /// Pass `""` or `"/"` as `path` to list the storage root.
    pub async fn file(&self, storage: &str, path: &str) -> Result<FileEntry> {
        let url = self.file_url(storage, path);
        let resp = self
            .send(Method::GET, url, |r| {
                r.header(header::ACCEPT, "application/json")
            })
            .await?;
        decode(check(resp).await?).await
    }

    /// Check whether a file exists without downloading metadata (`HEAD`).
    ///
    /// Returns `None` if the file does not exist.
    pub async fn file_state(&self, storage: &str, path: &str) -> Result<Option<FileState>> {
        let url = self.file_url(storage, path);
        let resp = self.send(Method::HEAD, url, |r| r).await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let resp = check(resp).await?;
        let flag = |name: &str| {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .is_some_and(parse_bool_header)
        };
        Ok(Some(FileState {
            read_only: flag("Read-Only"),
            // The API spec says `Currently-Printed`; Buddy firmware sends `Currently-Printing`.
            currently_printed: flag("Currently-Printed") || flag("Currently-Printing"),
        }))
    }

    /// Upload a file (`PUT /api/v1/files/{storage}/{path}`).
    ///
    /// The whole file is sent in one request. Use [`UploadOptions`] to start printing
    /// right away or to overwrite an existing file.
    ///
    /// A MINI+ (firmware 9.2.0) was seen to keep a newly uploaded file busy until it had been
    /// printed or stopped. Meanwhile, overwriting it failed with HTTP 500 and
    /// [`delete`](Self::delete) with HTTP 409.
    ///
    /// ```no_run
    /// # use prusalink::{PrusaLink, UploadOptions};
    /// # async fn run(printer: PrusaLink) -> prusalink::Result<()> {
    /// let gcode = std::fs::read("benchy.bgcode").expect("read file");
    /// printer
    ///     .upload("usb", "benchy.bgcode", gcode, UploadOptions::new().overwrite(true))
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn upload(
        &self,
        storage: &str,
        path: &str,
        contents: impl Into<Bytes>,
        options: UploadOptions,
    ) -> Result<()> {
        let body: Bytes = contents.into();
        let url = self.file_url(storage, path);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
        headers.insert("Print-After-Upload", sf_bool(options.print_after_upload));
        headers.insert("Overwrite", sf_bool(options.overwrite));
        let resp = self
            .send(Method::PUT, url, |r| {
                r.headers(headers.clone())
                    .timeout(options.timeout)
                    .body(body.clone())
            })
            .await?;
        check(resp).await.map(drop)
    }

    /// Start printing a file that is already on the printer
    /// (`POST /api/v1/files/{storage}/{path}`).
    ///
    /// Fails with HTTP 409 ([`Error::is_conflict`]) if a job is already running.
    pub async fn start_print(&self, storage: &str, path: &str) -> Result<()> {
        let url = self.file_url(storage, path);
        let resp = self.send(Method::POST, url, |r| r).await?;
        check(resp).await.map(drop)
    }

    /// Delete a file or folder (`DELETE /api/v1/files/{storage}/{path}`).
    ///
    /// Set `force` to delete non-empty folders. This cannot be undone.
    ///
    /// Fails with HTTP 409 ([`Error::is_conflict`]) if the printer is using the file.
    pub async fn delete(&self, storage: &str, path: &str, force: bool) -> Result<()> {
        let url = self.file_url(storage, path);
        let resp = self
            .send(Method::DELETE, url, |r| r.header("Force", sf_bool(force)))
            .await?;
        check(resp).await.map(drop)
    }

    /// Fetch a relative link from [`FileRefs`](crate::models::FileRefs), such as a
    /// thumbnail PNG or the raw file download.
    pub async fn download_ref(&self, href: &str) -> Result<Bytes> {
        let url = self.ref_url(href)?;
        let resp = self.send(Method::GET, url, |r| r).await?;
        Ok(check(resp).await?.bytes().await?)
    }

    // ----- transfers ------------------------------------------------------------------

    /// The running file transfer, or `None` (`GET /api/v1/transfer`).
    pub async fn transfer(&self) -> Result<Option<Transfer>> {
        self.get_optional_json(&["api", "v1", "transfer"]).await
    }

    /// Cancel a running transfer (`DELETE /api/v1/transfer/{id}`).
    pub async fn stop_transfer(&self, id: u64) -> Result<()> {
        let id = id.to_string();
        let url = self.url(&["api", "v1", "transfer", &id]);
        let resp = self.send(Method::DELETE, url, |r| r).await?;
        check(resp).await.map(drop)
    }

    // ----- cameras --------------------------------------------------------------------

    /// Cameras known to PrusaLink (`GET /api/v1/cameras`).
    ///
    /// Printers without camera support, such as the MINI, answer HTTP 404
    /// ([`Error::is_not_found`]).
    pub async fn cameras(&self) -> Result<Vec<Camera>> {
        let list: CameraList = self.get_json(&["api", "v1", "cameras"]).await?;
        Ok(list.into())
    }

    /// Latest image from the default camera (`GET /api/v1/cameras/snap`).
    ///
    /// Returns `None` if no image is available yet.
    pub async fn snapshot(&self) -> Result<Option<Bytes>> {
        self.get_optional_bytes(&["api", "v1", "cameras", "snap"])
            .await
    }

    /// Latest image from a specific camera (`GET /api/v1/cameras/{id}/snap`).
    pub async fn camera_snapshot(&self, camera_id: &str) -> Result<Option<Bytes>> {
        self.get_optional_bytes(&["api", "v1", "cameras", camera_id, "snap"])
            .await
    }

    // ----- plumbing -------------------------------------------------------------------

    fn url(&self, segments: &[&str]) -> Url {
        let mut url = self.inner.base.clone();
        {
            // The base URL is validated in `parse_base_url` to be usable as a base.
            let mut path = url
                .path_segments_mut()
                .expect("base URL validated as hierarchical");
            path.pop_if_empty();
            path.extend(segments);
        }
        url
    }

    fn file_url(&self, storage: &str, path: &str) -> Url {
        let mut segments = vec!["api", "v1", "files"];
        segments.extend(storage.split('/').filter(|s| !s.is_empty()));
        segments.extend(path.split('/').filter(|s| !s.is_empty()));
        self.url(&segments)
    }

    fn ref_url(&self, href: &str) -> Result<Url> {
        if href.starts_with("http://") || href.starts_with("https://") {
            return Url::parse(href).map_err(|e| Error::InvalidUrl(e.to_string()));
        }
        let (path, query) = href
            .split_once('?')
            .map_or((href, None), |(p, q)| (p, Some(q)));
        let mut url = self.inner.base.clone();
        let prefix = url.path().trim_end_matches('/').to_owned();
        url.set_path(&format!("{prefix}/{}", path.trim_start_matches('/')));
        url.set_query(query);
        Ok(url)
    }

    async fn get_json<T: DeserializeOwned>(&self, segments: &[&str]) -> Result<T> {
        let resp = self.send(Method::GET, self.url(segments), |r| r).await?;
        decode(check(resp).await?).await
    }

    async fn get_optional_json<T: DeserializeOwned>(&self, segments: &[&str]) -> Result<Option<T>> {
        let resp = self.send(Method::GET, self.url(segments), |r| r).await?;
        let resp = check(resp).await?;
        if resp.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        decode(resp).await.map(Some)
    }

    async fn get_optional_bytes(&self, segments: &[&str]) -> Result<Option<Bytes>> {
        let resp = self.send(Method::GET, self.url(segments), |r| r).await?;
        let resp = check(resp).await?;
        if resp.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        Ok(Some(resp.bytes().await?))
    }

    /// Send a request, handling authentication.
    ///
    /// For digest auth the cached challenge is used pre-emptively. If the printer answers
    /// 401 with a fresh challenge (first contact, or an expired nonce), the request is
    /// retried once with the new challenge. `build` may therefore be called twice.
    async fn send<F>(&self, method: Method, url: Url, build: F) -> Result<Response>
    where
        F: Fn(RequestBuilder) -> RequestBuilder,
    {
        let inner = &*self.inner;
        let digest_uri = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_owned(),
        };

        for attempt in 0..2 {
            let mut req = build(inner.http.request(method.clone(), url.clone()));
            match &inner.auth {
                Auth::None => {}
                Auth::ApiKey(key) => req = req.header("X-Api-Key", key),
                Auth::Digest { username, password } => {
                    if let Some(value) =
                        inner
                            .digest
                            .authorization(username, password, &method, &digest_uri)?
                    {
                        req = req.header(header::AUTHORIZATION, value);
                    }
                }
            }

            tracing::debug!(%method, %url, attempt, "PrusaLink request");
            let resp = req.send().await?;
            if resp.status() != StatusCode::UNAUTHORIZED {
                return Ok(resp);
            }

            let Auth::Digest { .. } = inner.auth else {
                return Err(Error::Unauthorized);
            };
            let challenge = resp
                .headers()
                .get_all(header::WWW_AUTHENTICATE)
                .iter()
                .filter_map(|v| v.to_str().ok())
                .find(|v| v.trim_start().to_ascii_lowercase().starts_with("digest"));
            match challenge {
                Some(challenge) if attempt == 0 => inner.digest.update(challenge)?,
                _ => {
                    inner.digest.clear();
                    return Err(Error::Unauthorized);
                }
            }
        }
        Err(Error::Unauthorized)
    }
}

/// Turn a non-success response into [`Error::Api`].
async fn check(resp: Response) -> Result<Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    if status == StatusCode::UNAUTHORIZED {
        return Err(Error::Unauthorized);
    }
    let text = resp.text().await.unwrap_or_default();
    let details = serde_json::from_str::<ApiErrorBody>(&text)
        .ok()
        .map(Box::new);
    let message = if details.is_none() && !text.is_empty() {
        Some(text)
    } else {
        None
    };
    Err(Error::Api {
        status: status.as_u16(),
        details,
        message,
    })
}

async fn decode<T: DeserializeOwned>(resp: Response) -> Result<T> {
    let bytes = resp.bytes().await?;
    serde_json::from_slice(&bytes).map_err(|source| Error::Decode {
        source,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// Structured-field boolean (RFC 8941) used by PrusaLink request headers.
fn sf_bool(value: bool) -> HeaderValue {
    HeaderValue::from_static(if value { "?1" } else { "?0" })
}

/// PrusaLink response headers use either RFC 8941 booleans or plain `true`/`false`.
fn parse_bool_header(value: &str) -> bool {
    matches!(value.trim(), "?1" | "1" | "true" | "True" | "TRUE")
}

fn parse_base_url(input: &str) -> Result<Url> {
    let input = input.trim();
    if input.is_empty() {
        return Err(Error::InvalidUrl("URL is empty".into()));
    }
    let with_scheme = if input.contains("://") {
        input.to_owned()
    } else {
        format!("http://{input}")
    };
    let mut url =
        Url::parse(&with_scheme).map_err(|e| Error::InvalidUrl(format!("{input}: {e}")))?;
    if url.cannot_be_a_base() || !matches!(url.scheme(), "http" | "https") {
        return Err(Error::InvalidUrl(format!(
            "{input}: expected an http:// or https:// URL"
        )));
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(base: &str) -> PrusaLink {
        PrusaLink::new(base, Auth::None).unwrap()
    }

    #[test]
    fn bare_host_gets_http_scheme() {
        assert_eq!(
            client("192.168.1.50").base_url().as_str(),
            "http://192.168.1.50/"
        );
        assert_eq!(
            client("prusa-mk4.local:8080").base_url().as_str(),
            "http://prusa-mk4.local:8080/"
        );
    }

    #[test]
    fn rejects_bad_urls() {
        for bad in ["", "   ", "ftp://printer", "file:///etc/hosts", "http://"] {
            assert!(
                matches!(PrusaLink::new(bad, Auth::None), Err(Error::InvalidUrl(_))),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn urls_keep_base_path_prefix() {
        let c = client("https://proxy.example.com/printers/mk4/");
        assert_eq!(
            c.url(&["api", "v1", "status"]).as_str(),
            "https://proxy.example.com/printers/mk4/api/v1/status"
        );
        assert_eq!(
            c.ref_url("/thumb/l/usb/BENCHY~1.BGC?ct=1")
                .unwrap()
                .as_str(),
            "https://proxy.example.com/printers/mk4/thumb/l/usb/BENCHY~1.BGC?ct=1"
        );
    }

    #[test]
    fn file_urls_are_percent_encoded() {
        let c = client("http://printer");
        assert_eq!(
            c.file_url("/usb", "/My Prints/benchy #2.bgcode").as_str(),
            "http://printer/api/v1/files/usb/My%20Prints/benchy%20%232.bgcode"
        );
        assert_eq!(
            c.file_url("usb", "").as_str(),
            "http://printer/api/v1/files/usb"
        );
    }

    #[test]
    fn bool_headers() {
        assert!(parse_bool_header("?1"));
        assert!(parse_bool_header("true"));
        assert!(!parse_bool_header("?0"));
        assert!(!parse_bool_header("false"));
    }
}
