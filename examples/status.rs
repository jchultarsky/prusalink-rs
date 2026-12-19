//! Print a one-shot summary of the printer: identity, state, temperatures and job.
//!
//! ```sh
//! PRUSALINK_URL=http://192.168.1.50 PRUSALINK_PASSWORD=xxxx cargo run --example status
//! ```

mod common;

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("❌ {err}");
        eprintln!(
            "   Setup help: https://github.com/jchultarsky/prusalink-rs/blob/main/docs/printer-setup.md"
        );
        std::process::exit(1);
    }
}

async fn run() -> prusalink::Result<()> {
    let printer = common::client_from_env()?;

    let version = printer.version().await?;
    let info = printer.info().await?;
    let status = printer.status().await?;
    let p = &status.printer;

    println!(
        "🖨️  {} ({})",
        info.name.as_deref().unwrap_or("Prusa printer"),
        info.hostname.as_deref().unwrap_or("unknown host"),
    );
    println!(
        "    API {} · firmware {}",
        version.api,
        version.firmware.as_deref().unwrap_or("n/a")
    );
    println!();
    println!("    State   {}", p.state);
    println!(
        "    Nozzle  {:>5.1} °C → {:>5.1} °C",
        p.temp_nozzle.unwrap_or_default(),
        p.target_nozzle.unwrap_or_default()
    );
    println!(
        "    Bed     {:>5.1} °C → {:>5.1} °C",
        p.temp_bed.unwrap_or_default(),
        p.target_bed.unwrap_or_default()
    );

    match printer.job().await? {
        Some(job) => {
            println!();
            println!("    Job #{}  {}", job.id, job.display_name().unwrap_or("?"));
            println!(
                "    {:.1}% · {} elapsed · {} left",
                job.progress,
                common::fmt_duration(job.time_printing),
                job.time_remaining
                    .map_or_else(|| "?".into(), common::fmt_duration),
            );
        }
        None => println!("\n    No active job."),
    }
    Ok(())
}
