//! Save the latest camera image to `snapshot.png`.
//!
//! ```sh
//! PRUSALINK_URL=http://192.168.1.50 PRUSALINK_PASSWORD=xxxx cargo run --example snapshot
//! ```

mod common;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let printer = common::client_from_env()?;

    for camera in printer.cameras().await? {
        let name = camera
            .config
            .as_ref()
            .and_then(|c| c.name.as_deref())
            .unwrap_or("?");
        println!(
            "📷 {} — {name} (connected: {})",
            camera.camera_id, camera.connected
        );
    }

    match printer.snapshot().await? {
        Some(png) => {
            tokio::fs::write("snapshot.png", &png).await?;
            println!("Saved snapshot.png ({} bytes)", png.len());
        }
        None => println!("No snapshot available yet."),
    }
    Ok(())
}
