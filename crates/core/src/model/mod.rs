//! Names, addresses, and the workspace as urepo resolved it.
//!
//! `names/` holds names and the addresses of tasks and releases, `values/` the values written as
//! text (commits, sizes, periods, versions, hashes, windows, gates, `DryRun`), and `workspace/` the
//! resolved workspace; `relative_path`, `runner_label`, `words` and `text` are shared by all three.

mod names;
pub mod relative_path;
pub(crate) mod runner_label;
mod text;
mod values;
pub mod words;
mod workspace;

// The types the views and the requests carry.
pub use names::address::TaskAddress;
pub use names::name::{
    EnvironmentName, ExtensionName, InstanceName, ProjectName, TaskName, ToolName,
};
pub use values::archive_format::ArchiveFormat;
pub use values::checksum::Checksum;
pub use values::commit::Commit;
pub use values::dry_run::DryRun;
pub use values::gate::Gate;
pub use values::hash::Hash;
pub(crate) use values::hash::sha256_hex;
pub use values::version::Version;
pub use workspace::image::Image;
pub use workspace::pattern::Pattern;
pub use workspace::project::{Origin, Project};
pub use workspace::release_table::Instances;
pub use workspace::task::{PlatformScope, Supplier};

// Exported for the suite, which tests these below the commands.
pub use names::address::{ReleaseAddress, TaskReference};
pub use names::name::{ImageName, NameError, VariableName};
pub use values::size::Size;
pub use values::window::Weekday;
pub use workspace::release_table::RolloutEntry;
pub use workspace::task::Task;
pub use workspace::workspace::{StoreSettings, Workspace};

pub(crate) use names::name::{ContractName, PortName, WorkspaceName};
pub(crate) use values::period::Period;
pub(crate) use values::window::{TimeOfDay, Window};
pub(crate) use workspace::contract::Contract;
pub(crate) use workspace::environment::{Environment, Gates};
pub(crate) use workspace::release_table::{ReleaseTable, Wave};
pub(crate) use workspace::stack::Stack;
