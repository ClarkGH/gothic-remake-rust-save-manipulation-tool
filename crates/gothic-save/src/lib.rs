mod container;
mod error;
mod limits;
mod oodle;
mod save;

pub use error::Error;
pub use save::Save;

pub type Result<T> = std::result::Result<T, Error>;

pub use oodle::Oodle;