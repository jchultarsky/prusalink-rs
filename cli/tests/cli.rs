//! Runs the `prusalink` binary against a mock printer.
//!
//! These tests never touch the system keychain: `login` runs with `--no-keychain`, and each
//! test has its own config file.

use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;
use wiremock::matchers::{body_string, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Cli {
    server: MockServer,
    dir: TempDir,
}

struct Run {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Cli {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    async fn mock(&self, verb: &str, at: &str, response: ResponseTemplate) {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(response)
            .mount(&self.server)
            .await;
    }

    async fn json(&self, at: &str, body: Value) {
        self.mock("GET", at, ResponseTemplate::new(200).set_body_json(body))
            .await;
    }

    async fn printing(&self, state: &str) {
        self.json(
            "/api/v1/status",
            json!({"printer": {"state": state, "temp_nozzle": 215.0, "target_nozzle": 215.0, "temp_bed": 60.0}}),
        )
        .await;
        self.json(
            "/api/v1/job",
            json!({"id": 7, "state": state, "progress": 42.0, "time_remaining": 600, "time_printing": 400,
                   "file": {"name": "LID~1.BGC", "display_name": "lid.bgcode", "path": "/usb"}}),
        )
        .await;
    }

    async fn files(&self) {
        self.json(
            "/api/v1/storage",
            json!({"storage_list": [{"path": "/usb/", "type": "USB", "available": true}]}),
        )
        .await;
        self.json(
            "/api/v1/files/usb",
            json!({"name": "usb", "type": "FOLDER", "children": [
                {"name": "PARTS~1", "display_name": "My Parts", "type": "FOLDER"},
                {"name": "BENCHY~1.BGC", "display_name": "benchy.bgcode", "type": "PRINT_FILE", "size": 1_712_345}
            ]}),
        )
        .await;
        self.json(
            "/api/v1/files/usb/PARTS~1",
            json!({"name": "PARTS~1", "type": "FOLDER", "children": [
                {"name": "LID~1.BGC", "display_name": "lid.bgcode", "type": "PRINT_FILE"}
            ]}),
        )
        .await;
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_prusalink"));
        // Settings on the developer's machine must not leak into the tests.
        for name in [
            "PRUSALINK_URL",
            "PRUSALINK_USER",
            "PRUSALINK_PASSWORD",
            "PRUSALINK_API_KEY",
            "RUST_LOG",
            "CLICOLOR_FORCE",
            "COLORTERM",
        ] {
            command.env_remove(name);
        }
        command
            .env("PRUSALINK_CONFIG", self.dir.path().join("config.toml"))
            .env("PRUSALINK_CACHE", self.dir.path().join("cache"))
            .current_dir(self.dir.path())
            .stdin(Stdio::null());
        command
    }

    /// Run with the mock printer's address.
    fn run(&self, args: &[&str]) -> Run {
        finish(
            self.command()
                .env("PRUSALINK_URL", self.server.uri())
                .args(args),
        )
    }
}

fn finish(command: &mut Command) -> Run {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().unwrap();
    Run {
        code: status.code(),
        out: String::from_utf8(stdout).unwrap(),
        err: String::from_utf8(stderr).unwrap(),
    }
}

impl Run {
    #[track_caller]
    fn succeeds(self) -> Self {
        assert_eq!(self.code, Some(0), "{}", self.err);
        self
    }

    #[track_caller]
    fn fails(self, parts: &[&str]) {
        assert_eq!(self.code, Some(1), "{}", self.err);
        for part in parts {
            assert!(self.err.contains(part), "no {part:?} in:\n{}", self.err);
        }
    }
}

fn no_content() -> ResponseTemplate {
    ResponseTemplate::new(204)
}

#[tokio::test(flavor = "multi_thread")]
async fn status_shows_the_job() {
    let cli = Cli::new().await;
    cli.printing("PRINTING").await;
    cli.json("/api/v1/info", json!({"hostname": "prusa-mini"}))
        .await;
    let run = cli.run(&["status"]).succeeds();
    for part in [
        "prusa-mini",
        "Printing",
        "lid.bgcode",
        "42%",
        "10m 00s left",
        "215.0 °C → 215 °C",
    ] {
        assert!(run.out.contains(part), "no {part:?} in:\n{}", run.out);
    }
    assert!(!run.out.contains('\x1b'), "colors in a pipe");
    assert!(
        cli.run(&["status", "--color", "always"])
            .out
            .contains('\x1b')
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_acts_on_the_current_job() {
    let cli = Cli::new().await;
    cli.printing("PRINTING").await;
    cli.mock("PUT", "/api/v1/job/7/pause", no_content()).await;
    let run = cli.run(&["pause"]).succeeds();
    assert!(run.err.contains("Pausing lid.bgcode"), "{}", run.err);
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_explains_a_refusal() {
    let cli = Cli::new().await;
    cli.printing("PRINTING").await;
    cli.mock("PUT", "/api/v1/job/7/pause", ResponseTemplate::new(409))
        .await;
    cli.run(&["pause"])
        .fails(&["Can't pause the print", "HTTP 409", "hint:"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn finished_job_cannot_be_stopped() {
    let cli = Cli::new().await;
    cli.printing("FINISHED").await;
    cli.run(&["stop", "--yes"]).fails(&["nothing is printing"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_needs_confirmation() {
    let cli = Cli::new().await;
    cli.printing("PRINTING").await;
    // No DELETE is mocked yet, so a request would fail differently.
    cli.run(&["stop"]).fails(&["needs a confirmation", "--yes"]);
    cli.mock("DELETE", "/api/v1/job/7", no_content()).await;
    cli.run(&["stop", "--yes"]).succeeds();
}

#[tokio::test(flavor = "multi_thread")]
async fn long_names_are_resolved_to_short_ones() {
    let cli = Cli::new().await;
    cli.printing("IDLE").await;
    cli.files().await;
    cli.mock("POST", "/api/v1/files/usb/PARTS~1/LID~1.BGC", no_content())
        .await;
    cli.run(&["print", "my parts/lid.bgcode"]).succeeds();
    cli.run(&["print", "/usb/My Parts/lid.bgcode"]).succeeds();
    cli.run(&["print", "nope.bgcode"])
        .fails(&["There is no \"nope.bgcode\" in /usb"]);
    cli.run(&["files", "/sdcard"])
        .fails(&["no storage named /sdcard", "Available: /usb"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn whole_storage_cannot_be_deleted() {
    let cli = Cli::new().await;
    cli.files().await;
    cli.run(&["delete", "/usb", "-r", "-y"])
        .fails(&["whole storage"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_sends_the_file() {
    let cli = Cli::new().await;
    cli.printing("IDLE").await;
    cli.files().await;
    fs::write(cli.dir.path().join("cube.gcode"), "G28\n").unwrap();
    Mock::given(method("PUT"))
        .and(path("/api/v1/files/usb/PARTS~1/cube.gcode"))
        .and(header("Print-After-Upload", "?1"))
        .and(header("Overwrite", "?0"))
        .and(body_string("G28\n"))
        .respond_with(ResponseTemplate::new(201))
        .expect(1)
        .mount(&cli.server)
        .await;
    let run = cli
        .run(&["upload", "cube.gcode", "--to", "/usb/My Parts", "--print"])
        .succeeds();
    assert!(
        run.err.contains("Uploaded /usb/My Parts/cube.gcode (4 B)"),
        "{}",
        run.err
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_explains_problems() {
    let cli = Cli::new().await;
    cli.printing("PRINTING").await;
    cli.files().await;
    fs::write(cli.dir.path().join("cube.gcode"), "G28\n").unwrap();
    fs::write(cli.dir.path().join("empty.gcode"), "").unwrap();
    cli.mock(
        "PUT",
        "/api/v1/files/usb/cube.gcode",
        ResponseTemplate::new(409),
    )
    .await;
    cli.run(&["upload", "cube.gcode"])
        .fails(&["Can't upload cube.gcode", "--overwrite"]);
    cli.run(&["upload", "cube.gcode", "--print"])
        .fails(&["state is Printing", "prusalink stop"]);
    cli.run(&["upload", "missing.gcode"])
        .fails(&["Can't read missing.gcode", "cause:"]);
    cli.run(&["upload", "empty.gcode"]).fails(&["is empty"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn monitor_exit_code_follows_the_print() {
    for (end, code) in [("FINISHED", 0), ("STOPPED", 1), ("ERROR", 1)] {
        let cli = Cli::new().await;
        Mock::given(path("/api/v1/status"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"printer": {"state": "PRINTING"}})),
            )
            .up_to_n_times(1)
            .mount(&cli.server)
            .await;
        cli.printing(end).await;
        let run = cli.run(&["monitor", "--interval", "1"]);
        assert_eq!(run.code, Some(code), "{end}: {}", run.err);
        assert_eq!(run.out.lines().count(), 2, "{}", run.out);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rust_log_controls_the_output() {
    let cli = Cli::new().await;
    cli.printing("PAUSED").await;
    let run = |level: Option<&str>| {
        let mut command = cli.command();
        command.env("PRUSALINK_URL", cli.server.uri()).arg("pause");
        if let Some(level) = level {
            command.env("RUST_LOG", level);
        }
        finish(&mut command).succeeds().err
    };
    let default = run(None);
    assert!(
        default.contains("INFO") && !default.contains("DEBUG"),
        "{default}"
    );
    assert_eq!(run(Some("warn")), "");
    assert!(run(Some("prusalink=debug")).contains("DEBUG prusalink::client"));
    let invalid = run(Some("prusalink=loud"));
    assert!(
        invalid.contains("RUST_LOG isn't valid") && invalid.contains("INFO"),
        "{invalid}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_settings_point_to_login() {
    let cli = Cli::new().await;
    finish(cli.command().arg("status")).fails(&["No printer is set up yet", "prusalink login"]);
    cli.mock("GET", "/api/v1/status", ResponseTemplate::new(401))
        .await;
    cli.run(&["status"])
        .fails(&["There is no password for this printer"]);
}

#[test]
fn unreachable_printer_is_explained() {
    // Port 9 (discard) has no listener.
    finish(Command::new(env!("CARGO_BIN_EXE_prusalink")).args([
        "--url",
        "127.0.0.1:9",
        "--api-key",
        "x",
        "status",
    ]))
    .fails(&[
        "Can't read the printer's status",
        "http://127.0.0.1:9",
        "hint:",
    ]);
}

/// A printer that wants digest auth. It accepts any digest for user `maker`.
async fn with_digest(cli: &Cli) {
    Mock::given(path("/api/version"))
        .and(|r: &wiremock::Request| {
            r.headers
                .get("authorization")
                .is_some_and(|v| v.to_str().unwrap().contains("username=\"maker\""))
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"api": "2.0.0"})))
        .mount(&cli.server)
        .await;
    cli.mock(
        "GET",
        "/api/version",
        ResponseTemplate::new(401).insert_header(
            "WWW-Authenticate",
            r#"Digest realm="Printer API", nonce="abc", algorithm=MD5"#,
        ),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn login_saves_and_logout_forgets() {
    let cli = Cli::new().await;
    with_digest(&cli).await;
    cli.json("/api/v1/info", json!({"hostname": "prusa-mini"}))
        .await;
    let config = cli.dir.path().join("config.toml");

    let run = cli
        .run(&["login", "--no-keychain", "--password", "s3cret"])
        .succeeds();
    assert!(!run.err.contains("s3cret"), "{}", run.err);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&config).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // Address and password now come from the file.
    let run = finish(cli.command().arg("info")).succeeds();
    assert!(run.out.contains("prusa-mini"), "{}", run.out);

    finish(cli.command().arg("logout")).succeeds();
    assert!(!config.exists());
    finish(cli.command().arg("logout")).succeeds();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_login_saves_nothing() {
    let cli = Cli::new().await;
    with_digest(&cli).await;
    cli.run(&[
        "login",
        "--no-keychain",
        "--user",
        "other",
        "--password",
        "x",
    ])
    .fails(&["nothing was saved", "authentication failed"]);
    assert!(!cli.dir.path().join("config.toml").exists());
    cli.run(&["login"])
        .fails(&["The password is missing", "PRUSALINK_PASSWORD"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_password_is_only_sent_to_its_printer() {
    let cli = Cli::new().await;
    with_digest(&cli).await;
    fs::write(
        cli.dir.path().join("config.toml"),
        "url = \"http://192.0.2.1/\"\nuser = \"maker\"\npassword = \"s3cret\"\n",
    )
    .unwrap();
    cli.run(&["info"])
        .fails(&["There is no password for this printer"]);
    for request in cli.server.received_requests().await.unwrap() {
        assert!(!request.headers.contains_key("authorization"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn broken_files_do_not_leak_the_password() {
    let cli = Cli::new().await;
    cli.printing("PAUSED").await;
    fs::write(cli.dir.path().join("config.toml"), "password = \"s3cret").unwrap();
    let run = finish(cli.command().arg("status"));
    assert!(!run.err.contains("s3cret"), "{}", run.err);
    run.fails(&["isn't valid", "prusalink login"]);

    fs::write(cli.dir.path().join(".env"), "PRUSALINK_PASSWORD=s3 cret\n").unwrap();
    fs::remove_file(cli.dir.path().join("config.toml")).unwrap();
    let run = cli.run(&["pause"]).succeeds();
    assert!(run.err.contains(".env file has a line"), "{}", run.err);
    assert!(!run.err.contains("cret"), "{}", run.err);
}

// ----- mirador ----------------------------------------------------------------------------

/// `prusalink mirador` with the test in Mirador's place.
struct MiradorPanel {
    child: Child,
    stdin: ChildStdin,
    messages: mpsc::Receiver<String>,
}

impl MiradorPanel {
    fn start(cli: &Cli, args: &[&str]) -> Self {
        let mut child = cli
            .command()
            .env("PRUSALINK_URL", cli.server.uri())
            .args(["mirador", "--interval", "1"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, messages) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines() {
                if tx.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take().unwrap();
        let mut panel = Self {
            child,
            stdin,
            messages,
        };
        panel.send(
            &json!({"type": "hello", "protocol": 1, "host_version": "1.24.0",
                           "plugin": "printer", "config": {}, "cwd": "/"}),
        );
        panel
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").unwrap();
    }

    /// Wait for a message that contains all of `parts`.
    #[track_caller]
    fn expect(&self, parts: &[&str]) -> Value {
        let mut seen = Vec::new();
        while let Ok(line) = self.messages.recv_timeout(Duration::from_secs(20)) {
            if parts.iter().all(|part| line.contains(part)) {
                return serde_json::from_str(&line).unwrap();
            }
            seen.push(line);
        }
        panic!("no message with {parts:?} in:\n{}", seen.join("\n"));
    }

    fn finish(self) -> Run {
        // Stdin stays open: the panel must not wait for it to close.
        let Self {
            child,
            stdin: _stdin,
            messages: _messages,
        } = self;
        let output = child.wait_with_output().unwrap();
        Run {
            code: output.status.code(),
            out: String::new(),
            err: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mirador_panel_follows_a_print() {
    let cli = Cli::new().await;
    let status = |state: &str| {
        json!({"printer": {"state": state, "temp_nozzle": 215.0, "temp_bed": 60.0},
               "job": {"id": 7, "progress": 42.0, "time_remaining": 600}})
    };
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(status("PRINTING")))
        .up_to_n_times(2)
        .mount(&cli.server)
        .await;
    cli.json("/api/v1/status", status("FINISHED")).await;
    cli.json(
        "/api/v1/job",
        json!({"id": 7, "state": "PRINTING", "progress": 42.0, "time_printing": 400,
               "file": {"name": "LID~1.BGC", "display_name": "lid\u{1b}.bgcode", "path": "/usb"}}),
    )
    .await;

    let mut panel = MiradorPanel::start(&cli, &[]);
    let ready = panel.expect(&["ready"]);
    assert_eq!(ready["protocol"], 1);
    panel.send(&json!({"type": "resize", "columns": 12, "rows": 6}));
    panel.send(&json!({"type": "a_later_addition"}));
    // Control characters would make Mirador close the panel.
    let frame = panel.expect(&["Printing", "10m left", "lid .bgcode", "━━━━━"]);
    assert_eq!(frame["counter"], "42%");
    let watch = panel.expect(&["\"watch\""]);
    assert_eq!(watch["text"], "lid .bgcode finished");
    panel.expect(&["Finished"]);

    panel.send(&json!({"type": "shutdown"}));
    panel.finish().succeeds();
    let requests = cli.server.received_requests().await.unwrap();
    assert!(requests.iter().all(|r| r.method.as_str() == "GET"));
}

#[tokio::test(flavor = "multi_thread")]
async fn mirador_panel_draws_the_model_and_remembers_it() {
    let cli = Cli::new().await;
    // A solid block of 10 x 10 x 10 mm.
    let mut code = String::from("M83\n");
    for layer in 1..=20 {
        writeln!(code, "G1 Z{}", f64::from(layer) / 2.0).unwrap();
        for line in 0..25 {
            let y = f64::from(line) * 0.4;
            writeln!(code, "G1 X0 Y{y}\nG1 X10 Y{y} E1").unwrap();
        }
    }
    // The panel must load the file once, no matter how often it starts.
    Mock::given(method("GET"))
        .and(path("/usb/BLOCK~1.GCO"))
        .respond_with(ResponseTemplate::new(200).set_body_string(code))
        .expect(1)
        .mount(&cli.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"printer": {"state": "PRINTING"}, "job": {"id": 7, "progress": 50.0}}),
        ))
        .up_to_n_times(2)
        .mount(&cli.server)
        .await;
    cli.json("/api/v1/status", json!({"printer": {"state": "IDLE"}}))
        .await;
    cli.json(
        "/api/v1/job",
        json!({"id": 7, "state": "PRINTING", "progress": 50.0, "time_printing": 400,
               "file": {"name": "BLOCK~1.GCO", "display_name": "block.gcode", "path": "/usb",
                        "refs": {"download": "/usb/BLOCK~1.GCO"}}}),
    )
    .await;

    let size = json!({"type": "resize", "columns": 96, "rows": 13});
    let mut panel = MiradorPanel::start(&cli, &[]);
    panel.send(&size);
    // Without COLORTERM, the picture's colors come from the terminal's 256.
    panel.expect(&["Printing", "block", "ansi:"]);
    panel.expect(&["Idle", "Last print ended today at", "ansi:"]);
    panel.send(&json!({"type": "shutdown"}));
    panel.finish().succeeds();

    let mut panel = MiradorPanel::start(&cli, &[]);
    panel.send(&size);
    panel.expect(&["Idle", "Last print ended today at", "ansi:"]);
    panel.send(&json!({"type": "shutdown"}));
    panel.finish().succeeds();
}

#[tokio::test(flavor = "multi_thread")]
async fn mirador_panel_explains_a_printer_that_does_not_answer() {
    let cli = Cli::new().await;
    // Nothing listens on the discard port.
    let panel = MiradorPanel::start(&cli, &["--url", "127.0.0.1:9"]);
    panel.expect(&["Not reachable"]);
    drop(panel.stdin);
    let output = panel.child.wait_with_output().unwrap();
    assert!(output.status.success());
}

#[tokio::test(flavor = "multi_thread")]
async fn mirador_panel_picks_up_a_new_login() {
    let cli = Cli::new().await;
    cli.printing("IDLE").await;
    let config = cli.dir.path().join("config.toml");
    let login = |password: &str| {
        format!(
            "url = \"{}\"\nuser = \"maker\"\npassword = \"{password}\"\n",
            cli.server.uri()
        )
    };
    fs::write(&config, login("old")).unwrap();
    // One refusal, then the mock printer from above answers.
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .respond_with(ResponseTemplate::new(401))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&cli.server)
        .await;
    let mut panel = MiradorPanel::start(&cli, &[]);
    panel.expect(&["Password refused", "prusalink login"]);
    panel.expect(&["Idle"]);
    panel.send(&json!({"type": "shutdown"}));
    panel.finish().succeeds();
}

#[tokio::test(flavor = "multi_thread")]
async fn mirador_panel_needs_a_login() {
    let cli = Cli::new().await;
    let panel = MiradorPanel::start(&cli, &["--url", ""]);
    panel.expect(&["ready"]);
    panel
        .finish()
        .fails(&["No printer is set up yet", "prusalink login"]);
}
