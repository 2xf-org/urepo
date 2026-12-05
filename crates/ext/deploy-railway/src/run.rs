//! `run`: point the Railway service at the image of the build, deploy it,
//! and wait until Railway reports it healthy or failed.

use std::time::Duration;

use urepo_api::{ExtensionError, RunAnswer, RunQuestion};
use urepo_sys::Sys;

use crate::SERVICE;
use crate::api::{Api, Instance};

/// The statuses of a deploy that Railway has not finished.
const WAITING: [&str; 5] = ["INITIALIZING", "QUEUED", "WAITING", "BUILDING", "DEPLOYING"];

/// The status of a deploy that Railway reports healthy.
const HEALTHY: &str = "SUCCESS";

/// How long Railway waits for the health check when the service does not
/// say.
const HEALTHCHECK_TIME: Duration = Duration::from_secs(300);

/// How long urepo waits beyond the health check, for the pull and the
/// start.
const START_TIME: Duration = Duration::from_secs(120);

/// The pause between two questions about the status of a deploy.
const PAUSE: Duration = Duration::from_secs(5);

/// The lines of each log that a failed deploy shows.
const LOG_LINES: u32 = 100;

/// The variable that holds the password that Railway pulls a private image
/// with.
const REGISTRY_TOKEN: &str = "RAILWAY_REGISTRY_TOKEN";

/// Makes the Railway service of the project run the image of the build.
pub(crate) async fn run(
    sys: &dyn Sys,
    question: &RunQuestion,
) -> Result<RunAnswer, ExtensionError> {
    let project = &question.project;
    let image = question.build.image.as_deref().ok_or_else(|| {
        ExtensionError::new(format!(
            "the build of {} at {} has no image\n  fix: urepo deploy {}@{} again, so a new build is made",
            project.name,
            question.build.commit.short(),
            project.name,
            question.environment
        ))
    })?;
    let api = Api::open(sys, &question.environment)?;
    let place = api.place().await?;
    let name = project.settings.get(SERVICE).unwrap_or(&project.name);
    let services = api.services(&place.project).await?;
    let Some((service, _)) = services.iter().find(|(_, found)| found == name) else {
        let mut names: Vec<&str> = services.iter().map(|(_, found)| found.as_str()).collect();
        names.sort_unstable();
        return Err(ExtensionError::new(format!(
            "the Railway project of {} has no service {name}; it has {}\n  fix: add service = \"<name>\" to [project.{}.deploy] in urepo.toml, with a name above",
            question.environment,
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(", ")
            },
            project.name
        )));
    };
    let before = api.instance(&place.environment, service).await?;
    let credentials = sys
        .variable(REGISTRY_TOKEN)
        .filter(|token| !token.is_empty())
        .map(|token| (owner(image), token));
    let message = format!(
        "urepo deploys {} {}",
        project.name,
        question.build.commit.short()
    );
    api.set_image(&place.environment, service, image, credentials, &message)
        .await?;
    let deploy = api.deploy(&place.environment, service).await?;
    let limit = before
        .healthcheck_timeout
        .map_or(HEALTHCHECK_TIME, Duration::from_secs)
        + START_TIME;
    let status = wait(sys, &api, &deploy, limit, name, &place.name).await?;
    if status != HEALTHY {
        let logs = api.logs(&deploy, LOG_LINES).await.unwrap_or_default();
        return Err(ExtensionError::new(format!(
            "the deploy of {name} in the Railway environment {} ended as {status}:\n{logs}\n  fix: correct what the logs show, then deploy again",
            place.name
        )));
    }
    let after = api.instance(&place.environment, service).await?;
    check(&after, &deploy, image, name, &place.name)?;
    Ok(RunAnswer {})
}

/// Asks for the status of the deploy `id` until Railway finishes it, for at
/// most `limit`, and answers with the last status. It never cancels the
/// deploy.
async fn wait(
    sys: &dyn Sys,
    api: &Api<'_>,
    id: &str,
    limit: Duration,
    service: &str,
    environment: &str,
) -> Result<String, ExtensionError> {
    let start = sys.now();
    loop {
        let last = match api.status(id).await {
            Ok(status) if !WAITING.contains(&status.as_str()) => return Ok(status),
            Ok(status) => status,
            Err(error) => error.to_string(),
        };
        if sys.now().duration_since(start) >= limit {
            let last = last.lines().next().unwrap_or_default();
            return Err(ExtensionError::new(format!(
                "Railway did not finish the deploy of {service} in the Railway environment {environment} in {} seconds, and urepo does not stop it; the last answer was {last}\n  fix: look at the deploy in Railway, then deploy again",
                limit.as_secs()
            )));
        }
        sys.sleep(PAUSE).await;
    }
}

/// Checks that the service runs the deploy `id` of `image`.
fn check(
    instance: &Instance,
    id: &str,
    image: &str,
    service: &str,
    environment: &str,
) -> Result<(), ExtensionError> {
    let runs_it = instance
        .latest
        .as_ref()
        .is_some_and(|(latest, status)| latest == id && status == HEALTHY);
    if runs_it && instance.image.as_deref() == Some(image) {
        return Ok(());
    }
    Err(ExtensionError::new(format!(
        "{service} in the Railway environment {environment} does not run {image} after the deploy: another deploy or change came after it\n  fix: deploy again"
    )))
}

/// The owner in the path of `image`, such as `acme` in
/// `ghcr.io/acme/a@sha256:5b0e`, which is the user that pulls it.
fn owner(image: &str) -> String {
    image
        .split('/')
        .nth(1)
        .unwrap_or("urepo")
        .split(['@', ':'])
        .next()
        .unwrap_or("urepo")
        .to_owned()
}
