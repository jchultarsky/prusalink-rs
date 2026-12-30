//! Keeps the last print between runs, so that the panel can show it again and doesn't load
//! the same file from the printer twice.

use std::fs;
use std::path::{Path, PathBuf};

use etcetera::BaseStrategy;
use serde::{Deserialize, Serialize};

use super::model::Model;
use super::{LastPrint, Source};

/// Another version's files are ignored.
const FORMAT: u32 = 1;

/// The first line of the file. The model's cells follow as bytes.
#[derive(Serialize, Deserialize)]
struct Header {
    format: u32,
    printer: String,
    last: LastPrint,
    /// The file that the model was made from.
    model: Option<(Source, Model)>,
}

/// What was kept: the last print, and the model with the file it was made from.
pub(super) type Kept = (LastPrint, Option<(Source, Model)>);

/// The file for a printer. `None` if there is no place for it.
pub(super) fn path(printer: &str) -> Option<PathBuf> {
    let folder = match std::env::var_os("PRUSALINK_CACHE").filter(|v| !v.is_empty()) {
        Some(folder) => folder.into(),
        None => etcetera::choose_base_strategy()
            .ok()?
            .cache_dir()
            .join("prusalink"),
    };
    let address = printer.split_once("://").map_or(printer, |(_, rest)| rest);
    let name: String = address
        .trim_end_matches('/')
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    Some(folder.join(format!("last-print-{name}.bin")))
}

pub(super) fn load(path: &Path, printer: &str) -> Option<Kept> {
    let file = fs::read(path).ok()?;
    let end = file.iter().position(|b| *b == b'\n')?;
    let header: Header = serde_json::from_slice(&file[..end]).ok()?;
    if header.format != FORMAT || header.printer != printer {
        return None;
    }
    let model = header.model.and_then(|(source, model)| {
        let model = model.restore(&file[end + 1..])?;
        Some((source, model))
    });
    Some((header.last, model))
}

/// Failing to save isn't worth bothering anyone: the panel only forgets the print.
pub(super) fn save(path: &Path, printer: &str, last: &LastPrint, model: Option<(&Source, &Model)>) {
    let header = Header {
        format: FORMAT,
        printer: printer.to_owned(),
        last: last.clone(),
        model: model.map(|(source, model)| (source.clone(), model.clone())),
    };
    let mut file = serde_json::to_vec(&header).expect("the header is plain data");
    file.push(b'\n');
    if let Some((_, model)) = model {
        file.extend(model.packed());
    }
    let write = || {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Replace the file in one step. Two panels must not mix their writes.
        let new = path.with_extension(format!("{}.new", std::process::id()));
        fs::write(&new, &file)?;
        fs::rename(&new, path)
    };
    if let Err(e) = write() {
        tracing::debug!(error = %e, "Can't keep the last print");
    }
}

#[cfg(test)]
mod tests {
    use super::super::{gcode, model};
    use super::*;

    #[test]
    fn the_last_print_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/folder/last.bin");
        let print = gcode::read(&model::tests::block(4));
        let model = Model::new(&print).unwrap();
        let last = LastPrint {
            name: "lid".into(),
            ended: Some(5),
            ..LastPrint::default()
        };
        let source = Source::default();
        assert!(load(&path, "http://a/").is_none());
        save(&path, "http://a/", &last, Some((&source, &model)));
        let kept = load(&path, "http://a/").unwrap();
        assert_eq!(kept, (last.clone(), Some((source, model))));
        // Another printer's print is of no use.
        assert!(load(&path, "http://b/").is_none());

        // A damaged model doesn't take the rest with it.
        let mut file = fs::read(&path).unwrap();
        file.truncate(file.len() - 9);
        fs::write(&path, file).unwrap();
        assert_eq!(load(&path, "http://a/"), Some((last, None)));
    }

    #[test]
    fn each_printer_has_its_own_file() {
        let name = |printer| path(printer).unwrap().file_name().unwrap().to_owned();
        assert_eq!(
            name("http://192.168.1.5:80/"),
            "last-print-192.168.1.5-80.bin"
        );
        assert_ne!(name("http://a/one/"), name("http://a/two/"));
    }
}
