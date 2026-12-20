//! Save a picture from a network camera, such as Prusa's `Buddy3D` camera, to `camera.png`.
//!
//! The `Buddy3D` camera is separate from the printer: PrusaLink doesn't know about it, so this
//! example reads the camera's own RTSP stream with `ffmpeg` (version 5 or later), which must
//! be installed. First set *Streaming* to *RTSP* in the camera's settings in Prusa Connect.
//! The stream is not encrypted and has no password: anyone on your network can watch it.
//!
//! ```sh
//! cargo run --example camera -- rtsp://192.168.1.60/live
//! ```
//!
//! For a camera that is connected to PrusaLink itself, see the `snapshot` example.

use std::process::{Command, ExitCode};

const OUTPUT: &str = "camera.png";

fn main() -> ExitCode {
    let Some(url) = std::env::args()
        .nth(1)
        .filter(|url| url.starts_with("rtsp://"))
    else {
        eprintln!("usage: camera rtsp://<camera address>/live");
        return ExitCode::from(2);
    };

    let result = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-loglevel", "error"])
        // Give up after 10 seconds (in microseconds) without an answer.
        .args(["-rtsp_transport", "tcp", "-timeout", "10000000"])
        .args(["-i", &url])
        .args(["-frames:v", "1", "-update", "1", "-y", OUTPUT])
        .status();

    match result {
        Ok(status) if status.success() => {
            println!("📷 Saved {OUTPUT}");
            ExitCode::SUCCESS
        }
        Ok(_) => {
            eprintln!("Could not read {url}: check the address and that RTSP streaming is on.");
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!("Could not run ffmpeg: {err}. Is it installed?");
            ExitCode::FAILURE
        }
    }
}
