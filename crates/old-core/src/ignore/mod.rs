//! Git's ignore rules, which the graph's walk and the inputs of a key share.

mod entry_kind;
mod ignore_file_error;
mod ignore_rules;

pub use entry_kind::EntryKind;
pub use ignore_file_error::IgnoreFileError;
pub use ignore_rules::IgnoreRules;
