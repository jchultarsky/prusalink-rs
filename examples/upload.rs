//! Upload a G-code file to USB storage, optionally starting the print.
//!
//! ```sh
//! PRUSALINK_URL=http://192.168.1.50 PRUSALINK_PASSWORD=xxxx \
//!     cargo run --example upload -- path/to/model.bgcode [--print]
//! ```

mod common;

use std::path::PathBuf;

use prusalink::UploadOptions;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next().map(PathBuf::from) else {
        eprintln!("usage: upload <file.gcode|file.bgcode> [--print]");
        std::process::exit(2);
    };
    let print = args.any(|a| a == "--print");

    let printer = common::client_from_env()?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("file name is not valid UTF-8")?
        .to_owned();
    let contents = tokio::fs::read(&path).await?;

    println!("Uploading {name} ({} bytes)…", contents.len());
    printer
        .upload(
            "usb",
            &name,
            contents,
            UploadOptions::new()
                .overwrite(true)
                .print_after_upload(print),
        )
        .await?;
    println!("✅ Uploaded{}", if print { " and printing" } else { "" });
    Ok(())
}
