//! A fake PrusaLink printer for trying the other examples without hardware.
//!
//! It simulates a 3DBenchy print that advances in real time (sped up 60×).
//!
//! ```sh
//! # terminal 1
//! cargo run --example mock_printer
//! # terminal 2 (PRUSALINK_URL defaults to the mock's address)
//! cargo run --example status
//! cargo run --example monitor
//! ```
//!
//! It accepts pause, resume, stop, upload and delete requests, but the simulated print
//! and the file list don't change.

use std::net::TcpListener;
use std::time::Instant;

use serde_json::json;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const ADDR: &str = "127.0.0.1:8088";
const TOTAL_SECS: f64 = 3726.0;
const SPEEDUP: f64 = 60.0;

/// Computes job progress from the time since the mock started.
#[derive(Clone)]
struct Simulation {
    started: Instant,
    /// Progress (percent) at which the simulated print starts.
    offset: f64,
}

impl Simulation {
    fn progress(&self) -> f64 {
        let elapsed = self.started.elapsed().as_secs_f64() * SPEEDUP;
        (self.offset + elapsed / TOTAL_SECS * 100.0).min(100.0)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn snapshot(&self) -> serde_json::Value {
        let progress = self.progress();
        let done = progress >= 100.0;
        let printed = (TOTAL_SECS * progress / 100.0) as u64;
        let wobble = (self.started.elapsed().as_secs_f64() * 0.7).sin();
        json!({
            "state": if done { "FINISHED" } else { "PRINTING" },
            "progress": (progress * 10.0).round() / 10.0,
            "time_printing": printed,
            "time_remaining": (TOTAL_SECS as u64).saturating_sub(printed),
            "temp_nozzle": if done { 180.0 } else { 215.0 + wobble * 0.6 },
            "target_nozzle": if done { 0.0 } else { 215.0 },
            "temp_bed": if done { 55.0 } else { 60.0 + wobble * 0.2 },
            "target_bed": if done { 0.0 } else { 60.0 },
            "axis_z": (progress / 100.0 * 48.0 * 100.0).round() / 100.0,
        })
    }
}

struct StatusResponder(Simulation);
impl Respond for StatusResponder {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        let s = self.0.snapshot();
        ResponseTemplate::new(200).set_body_json(json!({
            "printer": {
                "state": s["state"], "temp_nozzle": s["temp_nozzle"],
                "target_nozzle": s["target_nozzle"], "temp_bed": s["temp_bed"],
                "target_bed": s["target_bed"], "axis_z": s["axis_z"],
                "flow": 100, "speed": 100, "fan_hotend": 5300, "fan_print": 3900
            },
            "job": {
                "id": 271, "progress": s["progress"],
                "time_remaining": s["time_remaining"], "time_printing": s["time_printing"]
            },
            "storage": { "path": "/usb/", "name": "usb", "read_only": false }
        }))
    }
}

struct JobResponder(Simulation);
impl Respond for JobResponder {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        let s = self.0.snapshot();
        ResponseTemplate::new(200).set_body_json(json!({
            "id": 271, "state": s["state"], "progress": s["progress"],
            "time_remaining": s["time_remaining"], "time_printing": s["time_printing"],
            "file": {
                "name": "BENCHY~1.BGC",
                "display_name": "3DBenchy_0.4n_0.2mm_PLA_MK4S_1h2m.bgcode",
                "path": "/usb", "size": 1_712_345, "m_timestamp": 1_734_567_890,
                "refs": { "thumbnail": "/thumb/l/usb/BENCHY~1.BGC" },
                "meta": { "filament_type": "PLA", "layer_height": 0.2, "estimated_print_time": 3726 }
            }
        }))
    }
}

#[tokio::main]
async fn main() {
    let listener = TcpListener::bind(ADDR).expect("port 8088 is free");
    let server = MockServer::builder().listener(listener).start().await;
    let offset = std::env::var("MOCK_START_PROGRESS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);
    let sim = Simulation {
        started: Instant::now(),
        offset,
    };

    Mock::given(method("GET"))
        .and(path("/api/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "api": "2.0.0", "version": "2.1.2", "text": "PrusaLink (mock)",
            "firmware": "6.2.0+8899", "capabilities": { "upload-by-put": true }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "name": "Workshop MK4S", "hostname": "prusa-mk4s", "location": "Garage",
            "serial": "10589-3742441632176443", "nozzle_diameter": 0.4,
            "min_extrusion_temp": 170, "mmu": false
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/status"))
        .respond_with(StatusResponder(sim.clone()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/job"))
        .respond_with(JobResponder(sim.clone()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/storage"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "storage_list": [{
            "path": "/usb/", "name": "usb", "type": "USB", "read_only": false,
            "free_space": 15_032_385_536_u64, "total_space": 15_938_355_200_u64, "available": true
        }]})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/files/usb"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "FOLDER", "name": "usb", "read_only": false, "children": [
                { "name": "BENCHY~1.BGC", "display_name": "3DBenchy_0.4n_0.2mm_PLA_MK4S_1h2m.bgcode",
                  "type": "PRINT_FILE", "read_only": false, "size": 1_712_345, "m_timestamp": 1_734_567_890 },
                { "name": "CALIBR~1.BGC", "display_name": "calibration_cube_20mm.bgcode",
                  "type": "PRINT_FILE", "read_only": false, "size": 402_118, "m_timestamp": 1_734_100_000 },
                { "name": "PARTS", "display_name": "Parts", "type": "FOLDER",
                  "read_only": false, "m_timestamp": 1_734_000_000 }
            ]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/files/usb/PARTS"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "FOLDER", "name": "PARTS", "display_name": "Parts", "read_only": false,
            "children": [
                { "name": "LID~1.BGC", "display_name": "enclosure_lid.bgcode",
                  "type": "PRINT_FILE", "read_only": false, "size": 2_904_511, "m_timestamp": 1_734_050_000 }
            ]
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path_regex(r"^/api/v1/(job/\d+|files/.+)$"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/api/v1/(job/\d+/(pause|resume|continue)|files/.+)$",
        ))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/cameras"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/cameras/snap"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    println!("🖨️  Mock PrusaLink printer listening on {}", server.uri());
    println!("    Try: cargo run --example status   (Ctrl+C here to stop)");
    tokio::signal::ctrl_c().await.ok();
}
