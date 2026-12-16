//! Finds every address the radio mod uses in the title's exe, for any build
//! that keeps the same code shapes: script natives by their 64-bit ids (the
//! handlers name themselves), other functions and globals by masked byte
//! signatures that must match exactly once. A build where an entry is not
//! found gets a report that names it; the mod then refuses the part (group)
//! that needs it.
//!
//! No dependency on the loader: give it the exe's bytes (`Image::from_file`)
//! or a mapped image (`Image::from_mapped`).

pub mod image;
pub mod natives;
pub mod pattern;
pub mod resolve;
pub mod table;

#[cfg(feature = "make")]
pub mod make;

pub use image::Image;
pub use resolve::{Entry, Report, resolve};

/// Resolves the mod's whole list ([`table::ENTRIES`]).
pub fn resolve_all(image: &Image) -> Report {
    resolve(image, table::ENTRIES)
}
