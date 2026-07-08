mod error;
mod save;
mod oodle;
mod limits;

pub use error::Error;
pub use save::Save;

pub type Result<T> = std::result::Result<T, Error>;

pub use oodle::Oodle;