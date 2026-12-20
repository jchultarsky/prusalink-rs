//! List storages and the files at the root of each one.
//!
//! ```sh
//! PRUSALINK_URL=http://192.168.1.50 PRUSALINK_PASSWORD=xxxx cargo run --example files
//! ```

#![allow(clippy::cast_precision_loss)]

mod common;

#[tokio::main]
async fn main() -> prusalink::Result<()> {
    let printer = common::client_from_env()?;

    for storage in printer.storage().await? {
        if !storage.available {
            continue;
        }
        // Some printers, such as the MINI, don't report free space.
        let free = storage
            .free_space
            .map(|b| format!(", {:.1} GB free", b as f64 / 1e9))
            .unwrap_or_default();
        println!("📁 {} ({:?}{free})", storage.path, storage.kind);

        let root = printer.file(&storage.path, "/").await?;
        for entry in &root.children {
            let icon = if entry.is_folder() { "📂" } else { "📄" };
            let size = entry
                .size
                .map(|s| format!("{:.1} MB", s as f64 / 1e6))
                .unwrap_or_default();
            println!("   {icon} {:<48} {size:>9}", entry.display_name());
        }
    }
    Ok(())
}
