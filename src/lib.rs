//! # prusalink
//!
//! An async Rust client for [Prusa](https://www.prusa3d.com/) 3D printers using the
//! [PrusaLink](https://help.prusa3d.com/article/prusalink-and-prusa-connect_369366)
//! local HTTP API.
//!
//! It works with printers running Buddy firmware (MK4/MK4S, MK3.9, XL, MINI/MINI+,
//! CORE One), which have PrusaLink built in, and with MK3/MK3S/MK2.5 printers running
//! PrusaLink on a Raspberry Pi.
//!
//! ## Quick start
//!
//! ```no_run
//! use prusalink::{Auth, PrusaLink};
//!
//! #[tokio::main]
//! async fn main() -> prusalink::Result<()> {
//!     // Credentials are on the printer: Settings → Network → PrusaLink.
//!     let printer = PrusaLink::new("http://192.168.1.50", Auth::digest("maker", "password"))?;
//!
//!     let status = printer.status().await?;
//!     println!("Printer is {}", status.printer.state);
//!
//!     if let Some(job) = printer.job().await? {
//!         println!(
//!             "Printing {} — {:.0}% done",
//!             job.display_name().unwrap_or("?"),
//!             job.progress
//!         );
//!     }
//!     Ok(())
//! }
//! ```
//!
//! ## What's covered
//!
//! | Area | Methods |
//! |---|---|
//! | Printer | [`version`](PrusaLink::version), [`info`](PrusaLink::info), [`status`](PrusaLink::status) |
//! | Jobs | [`job`](PrusaLink::job), [`pause_job`](PrusaLink::pause_job), [`resume_job`](PrusaLink::resume_job), [`stop_job`](PrusaLink::stop_job), [`continue_job`](PrusaLink::continue_job) |
//! | Files | [`storage`](PrusaLink::storage), [`file`](PrusaLink::file), [`file_state`](PrusaLink::file_state), [`upload`](PrusaLink::upload), [`start_print`](PrusaLink::start_print), [`delete`](PrusaLink::delete), [`download_ref`](PrusaLink::download_ref) |
//! | Transfers | [`transfer`](PrusaLink::transfer), [`stop_transfer`](PrusaLink::stop_transfer) |
//! | Cameras | [`cameras`](PrusaLink::cameras), [`snapshot`](PrusaLink::snapshot), [`camera_snapshot`](PrusaLink::camera_snapshot) |
//!
//! ## Authentication
//!
//! PrusaLink uses HTTP Digest authentication by default; see [`Auth`] for where to
//! find the credentials on each printer, and the
//! [printer setup guide](https://github.com/jchultarsky/prusalink-rs/blob/main/docs/printer-setup.md)
//! for enabling PrusaLink and finding the printer's IP address. The client caches the digest challenge, so
//! only the first request pays for the extra 401 round trip.
//!
//! ## Errors
//!
//! Every method returns [`Result`]. [`Error`] separates transport problems, rejected
//! credentials, and HTTP errors from the printer; the helpers
//! [`Error::is_not_found`] and [`Error::is_conflict`] cover the common cases
//! ("no such job" and "the printer is busy").
//!
//! ## Cargo features
//!
//! - `rustls` *(default)*: HTTPS via rustls. Only needed if the printer sits behind
//!   an HTTPS reverse proxy; PrusaLink itself speaks plain HTTP.
//! - `native-tls`: HTTPS via the operating system's TLS stack.

#![cfg_attr(docsrs, feature(doc_cfg))]

mod auth;
mod client;
mod error;
pub mod models;

pub use auth::Auth;
pub use client::{PrusaLink, PrusaLinkBuilder, UploadOptions};
pub use error::{ApiErrorBody, Error, Result};
pub use models::{FileEntry, Job, JobState, PrinterState, Status};
