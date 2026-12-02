//! Extensions: the trait, the messages of their questions, and the registry
//! of the enabled ones.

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
    ApplyAnswer, ApplyRequest, CurrentAnswer, CurrentRequest, DiscoverAnswer, DiscoverRequest,
    DiscoveredProject, InputsAnswer, InputsRequest, InstancesAnswer, InstancesRequest,
    MessageVersion, PlanAnswer, PlanRequest, ProjectTask, Question, Request, Step, TasksAnswer,
    TasksRequest,
};

// Capability traits.
pub use extension::Extension;

// Exported for the suite, which tests these below the commands.
pub use registry::Registry;
