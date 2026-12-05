mod attributes;
mod container;
mod edit;
mod error;
mod gvas;
mod inventory;
mod io;
mod limits;
mod oodle;
mod ops;
mod passages;
mod quests;
mod sidecar;
#[cfg(test)]
mod testkit;
mod text;

pub use container::Container;
pub use edit::{PackOptions, Packed, export, pack, sha256_hex};
pub use error::Error;
pub use gvas::validate;
pub use io::{read_capped, write_new};
pub use limits::{MAX_COMPRESSED_PAYLOAD, MAX_SIDECAR_BYTES};
pub use oodle::Oodle;
pub use quests::EQUEST_STATES;
pub use sidecar::Sidecar;
pub use text::printable;

pub type Result<T> = std::result::Result<T, Error>;
