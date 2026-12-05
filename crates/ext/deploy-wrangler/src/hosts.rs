//! The hosts of the routes of an environment, and whether they answer.

use std::pin::pin;
use std::time::Duration;

use futures::future::{self, Either};
use urepo_api::ExtensionError;
use urepo_sys::{Method, Request, Sys};

/// How long a host of the environment has to answer after the deploy.
const ANSWER_TIME: Duration = Duration::from_secs(90);

/// How long one request to a host may wait.
const REQUEST_TIME: Duration = Duration::from_secs(10);

/// The pause between two requests to a host that did not answer.
const PAUSE: Duration = Duration::from_secs(3);

/// Waits until `https://<host>/` answers with a success, for at most
/// [`ANSWER_TIME`].
///
/// # Errors
///
/// When the host gives no success in that time.
pub(crate) async fn wait_for(
    sys: &dyn Sys,
    host: &str,
    environment: &str,
) -> Result<(), ExtensionError> {
    let start = sys.now();
    loop {
        let Err(answer) = ask(sys, host).await else {
            return Ok(());
        };
        if sys.now().duration_since(start) >= ANSWER_TIME {
            return Err(not_answered(host, environment, &answer));
        }
        sys.sleep(PAUSE).await;
    }
}

/// Checks one time that `https://<host>/` answers with a success.
///
/// # Errors
///
/// When it does not.
pub(crate) async fn check(
    sys: &dyn Sys,
    host: &str,
    environment: &str,
) -> Result<(), ExtensionError> {
    ask(sys, host)
        .await
        .map_err(|answer| not_answered(host, environment, &answer))
}

fn not_answered(host: &str, environment: &str, answer: &str) -> ExtensionError {
    ExtensionError::new(format!(
        "{environment} does not answer at https://{host}/ after the deploy: {answer}\n  fix: check the routes of {environment} in the wrangler config, then deploy again"
    ))
}

/// Sends `GET https://<host>/`, and says what came back when it is not a
/// success.
async fn ask(sys: &dyn Sys, host: &str) -> Result<(), String> {
    let request = Request {
        method: Method::Get,
        url: format!("https://{host}/"),
        headers: vec![("User-Agent".to_owned(), "urepo".to_owned())],
        body: Vec::new(),
    };
    match future::select(pin!(sys.http(request)), pin!(sys.sleep(REQUEST_TIME))).await {
        Either::Left((Ok(response), _)) if (200..300).contains(&response.status) => Ok(()),
        Either::Left((Ok(response), _)) => Err(format!("status {}", response.status)),
        Either::Left((Err(error), _)) => Err(error.to_string()),
        Either::Right(((), _)) => Err(format!(
            "no answer in {} seconds",
            REQUEST_TIME.as_secs()
        )),
    }
}
