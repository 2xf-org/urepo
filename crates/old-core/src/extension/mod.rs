//! Extensions: the trait, the requests and answers of its questions, and the
//! registry of the enabled ones.

mod extension;
mod extension_catalog;
mod extension_error;
mod message;
mod registry;

// The types the views and the requests carry.
pub use extension::Reply;
pub use extension_catalog::ExtensionCatalog;
pub use extension_error::ExtensionError;
pub use message::{
    ApplyAnswer, ApplyRequest, DiscoverAnswer, DiscoverRequest, DiscoveredProject, InputsAnswer,
    InputsRequest, PlanAnswer, PlanRequest, ProjectTask, Question, Step, TasksAnswer, TasksRequest,
};

// Capability traits.
pub use extension::Extension;

// Exported for the suite, which tests these below the commands.
pub use registry::Registry;
