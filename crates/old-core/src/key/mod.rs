//! The key of a task: its document, canonical JSON, BLAKE3, and the hash of
//! its inputs with patterns and git's ignore rules.

pub(crate) mod canonical;
mod input_cache;
mod input_files;
mod key;
mod key_document;
mod key_error;
mod path_selector;
mod tool_pin;

// The types the views and the requests carry.
pub use key::Key;

// Exported for the suite, which tests these below the commands.
pub use input_files::InputFiles;
pub use key_document::{After, KeyDocument, KeyPlatform};
pub use key_error::KeyError;
pub use tool_pin::ToolPin;

pub(crate) use input_cache::InputCache;
pub(crate) use input_files::InputFile;
pub(crate) use path_selector::PathSelector;
