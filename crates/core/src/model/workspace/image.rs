//! An image a project builds.

use std::path::PathBuf;

use serde::Serialize;

use crate::model::names::name::ImageName;
use crate::model::relative_path;
use crate::model::workspace::pattern::Pattern;

/// A container image declared by `[image.N]`, with every default applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Image {
    /// The name of the image in its project.
    pub name: ImageName,
    /// The Dockerfile, relative to the project folder.
    #[serde(serialize_with = "relative_path::serialize")]
    pub dockerfile: PathBuf,
    /// The build stage, or `None` for the last one.
    pub target: Option<String>,
    /// The files that enter the image, as input patterns.
    pub context: Vec<Pattern>,
}
