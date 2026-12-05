//! The deploy extension of urepo for Railway: `deploy = "railway"`.
//!
//! It reads `service`, `image`, and `dockerfile` of
//! `[project.<name>.deploy]`. Its build and its deploy are not built yet, so
//! a deploy with it is refused.

use urepo_api::Deploy;

/// The keys of `[project.<name>.deploy]` that it reads: the name of the
/// Railway service, the image in place of the registry of the forge, and the
/// Dockerfile in place of `<folder of the project>/Dockerfile`.
const SETTINGS: [&str; 3] = ["service", "image", "dockerfile"];

/// The deploy extension for Railway.
#[derive(Clone, Copy, Debug, Default)]
pub struct Railway;

impl Deploy for Railway {
    fn name(&self) -> &str {
        "railway"
    }

    fn settings(&self) -> Vec<String> {
        SETTINGS.map(str::to_owned).to_vec()
    }
}
