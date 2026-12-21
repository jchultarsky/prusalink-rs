//! `files`, `upload`, `print` and `delete`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use clap::ArgMatches;
use prusalink::models::Storage;
use prusalink::{FileEntry, PrinterState, PrusaLink, UploadOptions};

use crate::error::{CliError, Context, Result};
use crate::ui::{self, BLUE, BOLD, DIM, clean, paint};

/// A file or folder found on the printer.
struct Located {
    /// API path of the storage, such as `/usb`.
    storage: String,
    /// Path inside the storage, made of the short names the API expects.
    path: String,
    /// The same location with long names, for messages.
    display: String,
    is_folder: bool,
}

/// `prusalink files`
pub(crate) async fn list(printer: &PrusaLink, args: &ArgMatches) -> Result<()> {
    let mut out = String::new();
    if let Some(path) = args.get_one::<String>("path") {
        let found = locate(printer, path).await?;
        if !found.is_folder {
            return Err(CliError::new(format!(
                "{} is a file, not a folder",
                found.display
            )));
        }
        let folder = read_folder(printer, &found).await?;
        let _ = writeln!(out, "{}", paint(BOLD, &found.display));
        write_entries(&mut out, &folder.children);
    } else {
        for (i, storage) in storages(printer).await?.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let root = Located::root(storage);
            let folder = read_folder(printer, &root).await?;
            let free = storage
                .free_space
                .map(|b| paint(DIM, format_args!("  {} free", ui::size(b))))
                .unwrap_or_default();
            let _ = writeln!(out, "{}{free}", paint(BOLD, &root.display));
            write_entries(&mut out, &folder.children);
        }
    }
    ui::print(&out)
}

fn write_entries(out: &mut String, entries: &[FileEntry]) {
    if entries.is_empty() {
        let _ = writeln!(out, "  {}", paint(DIM, "(empty)"));
        return;
    }
    let mut rows: Vec<_> = entries
        .iter()
        .map(|e| (e, clean(e.display_name())))
        .collect();
    rows.sort_by_cached_key(|(e, name)| (!e.is_folder(), name.to_lowercase()));
    let width = rows
        .iter()
        .map(|(_, n)| n.chars().count())
        .max()
        .unwrap_or(0);
    for (entry, name) in rows {
        let _ = if entry.is_folder() {
            writeln!(out, "  {}", paint(BLUE.bold(), format_args!("{name}/")))
        } else if let Some(size) = entry.size {
            writeln!(
                out,
                "  {name:<width$}  {}",
                paint(DIM, format_args!("{:>8}", ui::size(size)))
            )
        } else {
            writeln!(out, "  {name}")
        };
    }
}

/// `prusalink upload`
pub(crate) async fn upload(printer: &PrusaLink, args: &ArgMatches) -> Result<()> {
    let file = args.get_one::<PathBuf>("file").expect("is required");
    let start = args.get_flag("print");
    let overwrite = args.get_flag("overwrite");

    let (name, contents) = read_local(file).await?;
    if start {
        // Find out now, not after sending a large file.
        ensure_can_print(printer).await?;
    }
    let folder = match args.get_one::<String>("to") {
        Some(path) => locate(printer, path).await?,
        None => Located::root(&default_storage(printer).await?),
    };
    if !folder.is_folder {
        return Err(
            CliError::new(format!("{} is a file, not a folder", folder.display))
                .hint("--to takes a folder. The uploaded file keeps its own name."),
        );
    }

    let size = ui::size(contents.len() as u64);
    let shown = clean(&name);
    let target = format!("{}/{shown}", folder.display);
    let spinner = ui::spinner(format!("Uploading {shown} ({size}) to {}", folder.display));
    let result = printer
        .upload(
            &folder.storage,
            &format!("{}/{name}", folder.path),
            contents,
            UploadOptions::new()
                .overwrite(overwrite)
                .print_after_upload(start),
        )
        .await;
    spinner.finish_and_clear();

    result.map_err(|e| {
        let conflict = e.is_conflict();
        let e = CliError::api(format!("Can't upload {shown}"), &e);
        match (conflict, overwrite) {
            (true, false) => e.hint(format!(
                "{target} probably exists already. Pass --overwrite to replace it."
            )),
            (true, true) => {
                e.hint("The printer may be using that file. Try again after the print.")
            }
            _ => e,
        }
    })?;
    tracing::info!("Uploaded {target} ({size})");
    if start {
        tracing::info!("Starting the print. Follow it with `prusalink monitor`");
    }
    Ok(())
}

/// Read the file to upload, and return its name and contents.
async fn read_local(file: &Path) -> Result<(String, Vec<u8>)> {
    let shown = file.display();
    if file.is_dir() {
        return Err(
            CliError::new(format!("{shown} is a folder")).hint("Upload one file at a time.")
        );
    }
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| CliError::new(format!("{shown} doesn't have a usable file name")))?;
    let printable = file.extension().is_some_and(|ext| {
        ["gcode", "bgcode", "gco", "g", "bgc"]
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    });
    if !printable {
        tracing::warn!("{name} doesn't look like G-code, so the printer may refuse it");
    }
    let contents = tokio::fs::read(file)
        .await
        .map_err(|e| CliError::new(format!("Can't read {shown}")).cause(&e))?;
    if contents.is_empty() {
        return Err(CliError::new(format!("{shown} is empty"))
            .hint("Export the G-code from your slicer again."));
    }
    Ok((name.to_owned(), contents))
}

/// `prusalink print`
pub(crate) async fn print(printer: &PrusaLink, args: &ArgMatches) -> Result<()> {
    let path = args.get_one::<String>("path").expect("is required");
    ensure_can_print(printer).await?;
    let file = locate(printer, path).await?;
    if file.is_folder {
        return Err(
            CliError::new(format!("{} is a folder, not a file", file.display)).hint(format!(
                "`prusalink files \"{}\"` shows what is in it.",
                file.display
            )),
        );
    }
    printer
        .start_print(&file.storage, &file.path)
        .await
        .map_err(|e| {
            let conflict = e.is_conflict();
            let e = CliError::api(format!("Can't print {}", file.display), &e);
            if conflict {
                e.hint("The printer can't start a print now. Check its screen.")
            } else {
                e
            }
        })?;
    tracing::info!(
        "Printing {}. Follow it with `prusalink monitor`",
        file.display
    );
    Ok(())
}

/// `prusalink delete`
pub(crate) async fn delete(printer: &PrusaLink, args: &ArgMatches) -> Result<()> {
    let path = args.get_one::<String>("path").expect("is required");
    let recursive = args.get_flag("recursive");
    let target = locate(printer, path).await?;
    if target.path.is_empty() {
        return Err(CliError::new(format!(
            "{} is a whole storage, so it can't be deleted",
            target.display
        ))
        .hint("Name a file or folder inside it."));
    }
    let what = match (target.is_folder, recursive) {
        (true, true) => " and everything in it",
        _ => "",
    };
    ui::confirm(
        &format!("Delete {}{what}? This can't be undone.", target.display),
        args.get_flag("yes"),
    )?;
    printer
        .delete(&target.storage, &target.path, recursive)
        .await
        .map_err(|e| {
            let conflict = e.is_conflict();
            let e = CliError::api(format!("Can't delete {}", target.display), &e);
            match (conflict, target.is_folder && !recursive) {
                (true, true) => e.hint("If the folder isn't empty, pass --recursive."),
                (true, false) => e.hint(
                    "The printer is using it. A file that was just uploaded can stay busy until it \
                     has been printed.",
                ),
                _ => e,
            }
        })?;
    tracing::info!("Deleted {}", target.display);
    Ok(())
}

async fn ensure_can_print(printer: &PrusaLink) -> Result<()> {
    let state = printer
        .status()
        .await
        .context("Can't read the printer's status")?
        .printer
        .state;
    // Let the printer decide about states this version doesn't know.
    if state.can_start_print() || state == PrinterState::Unknown {
        return Ok(());
    }
    let e = CliError::new(format!(
        "Can't start a print now (the printer's state is {state})"
    ));
    Err(if state.has_active_job() {
        e.hint("Wait for the current print (`prusalink monitor`) or cancel it (`prusalink stop`).")
    } else {
        e.hint("Check the printer's screen.")
    })
}

impl Located {
    fn root(storage: &Storage) -> Self {
        let path = format!("/{}", storage.path.trim_matches('/'));
        Self {
            display: clean(&path),
            storage: path,
            path: String::new(),
            is_folder: true,
        }
    }
}

async fn storages(printer: &PrusaLink) -> Result<Vec<Storage>> {
    let mut storages = printer
        .storage()
        .await
        .context("Can't read the printer's storage")?;
    storages.retain(|s| s.available);
    if storages.is_empty() {
        return Err(CliError::new("The printer has no storage available")
            .hint("Check that a USB drive is plugged in to the printer."));
    }
    Ok(storages)
}

async fn default_storage(printer: &PrusaLink) -> Result<Storage> {
    storages(printer)
        .await?
        .into_iter()
        .find(|s| s.read_only != Some(true))
        .ok_or_else(|| CliError::new("All of the printer's storage is read-only"))
}

async fn read_folder(printer: &PrusaLink, folder: &Located) -> Result<FileEntry> {
    printer
        .file(&folder.storage, &folder.path)
        .await
        .context(format!("Can't list {}", folder.display))
}

/// Find a file or folder by the names people see.
///
/// The API wants short names (`BENCHY~1.BGC`), while `files` and the printer's screen show
/// long ones, so each part of the path is looked up in its folder. Paths that start with
/// `/` begin with the storage; others are looked up in the first one.
async fn locate(printer: &PrusaLink, input: &str) -> Result<Located> {
    let mut parts = input.split('/').filter(|p| !p.is_empty() && *p != ".");
    let storages = storages(printer).await?;
    let storage = if input.starts_with('/') {
        let name = parts.next().unwrap_or_default();
        storages
            .iter()
            .find(|s| s.path.trim_matches('/').eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                let known: Vec<_> = storages.iter().map(|s| Located::root(s).display).collect();
                CliError::new(format!("The printer has no storage named /{name}"))
                    .hint(format!("Available: {}", known.join(", ")))
            })?
    } else {
        &storages[0]
    };

    let mut at = Located::root(storage);
    for part in parts {
        let children = if at.is_folder {
            read_folder(printer, &at).await?.children
        } else {
            Vec::new()
        };
        let entry = find(&children, part).ok_or_else(|| {
            CliError::new(format!("There is no \"{part}\" in {}", at.display)).hint(format!(
                "`prusalink files \"{}\"` shows what is there.",
                at.display
            ))
        })?;
        let _ = write!(at.path, "/{}", entry.name);
        let _ = write!(at.display, "/{}", clean(entry.display_name()));
        at.is_folder = entry.is_folder();
    }
    Ok(at)
}

/// Match a long or short name, exactly if possible, else ignoring case like the printer's
/// file system does.
fn find<'a>(children: &'a [FileEntry], name: &str) -> Option<&'a FileEntry> {
    let lower = name.to_lowercase();
    children
        .iter()
        .find(|e| e.display_name() == name || e.name == name)
        .or_else(|| {
            children.iter().find(|e| {
                e.display_name().to_lowercase() == lower || e.name.to_lowercase() == lower
            })
        })
}
