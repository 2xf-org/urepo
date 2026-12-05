//! `urepo up`: start the local services of a project, wait until they are
//! ready, and follow their logs.

use serde::Serialize;
use urepo_core::service::{self, ServiceError};
use urepo_sys::{BoxFuture, Stream, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::failure::Failure;
use crate::render::report::{Outcome, Report};
use crate::render::table::Table;
use crate::repository::Repository;

/// `urepo up`.
pub(crate) const COMMAND: Command = Command {
    name: "up",
    summary: "Start local services",
    help: HELP,
    options: &[Opt::flag("--json")],
    run: start,
};

/// `urepo up --help`.
const HELP: &str = concat!(
    "Start local services.\n",
    "\n",
    "Usage: urepo up [project] [options]\n",
    "\n",
    "Arguments:\n",
    "  project   A project, such as a, for its services and the services that it runs with\n",
    "            Nothing, for the services of every project below this folder\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn start<'a>(sys: &'a dyn Sys, arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(up(sys, arguments))
}

/// What `urepo up` and `urepo down` show: one row for each service. The
/// text and the JSON both render it.
#[derive(Serialize)]
pub(crate) struct ServicesView<R> {
    pub(crate) services: Vec<R>,
}

/// One row of `urepo up`.
#[derive(Serialize)]
struct UpRow {
    service: String,
    address: Option<String>,
    state: String,
}

/// Runs `urepo up`. The text follows the logs after the table, until the
/// logs end or something asks urepo to stop. The JSON is one value, so it
/// follows no logs.
async fn up(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let repository = Repository::open(sys).await?;
    let name = match arguments.words.as_slice() {
        [] => None,
        [name] => Some(name.as_str()),
        _ => {
            return Err(Failure::usage(
                "urepo up takes one project at most\n  fix: urepo up a",
            ));
        }
    };
    let checkout = repository.checkout(sys);
    let local = service::open(&checkout);
    let selected = local.select(name, &repository.folder)?;
    let view = ServicesView {
        services: local
            .up(&selected)
            .await?
            .into_iter()
            .map(|service| UpRow {
                state: service.state.to_string(),
                address: service.address,
                service: service.service,
            })
            .collect(),
    };
    if arguments.json() {
        return Ok(Report::of(json(&view)));
    }
    let mut table = Table::default();
    for row in &view.services {
        table.push([
            row.service.clone(),
            row.address.clone().unwrap_or_default(),
            row.state.clone(),
        ]);
    }
    crate::print(Stream::Out, table.render().as_bytes());
    let ended = local
        .follow(&selected, |chunk| crate::print(chunk.stream, &chunk.bytes))
        .await?;
    Ok(Report {
        status: ended.map_or(0, |signal| signal.exit_status()),
        ..Report::default()
    })
}

/// The JSON of `view`, with one service on each line.
pub(crate) fn json<R: Serialize>(view: &ServicesView<R>) -> String {
    let rows: Vec<String> = view
        .services
        .iter()
        .map(|row| serde_json::to_string(row).expect("a row is JSON"))
        .collect();
    if rows.is_empty() {
        "{\"services\": []}\n".to_owned()
    } else {
        format!("{{\"services\": [\n  {}\n]}}\n", rows.join(",\n  "))
    }
}

/// The failure of a command of local services: a mistake of the command
/// line or of the file exits with 2, and a failure of the services, or no
/// services to start, with 1.
impl From<ServiceError> for Failure {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::Full
            | ServiceError::NoneBelow
            | ServiceError::Machine(_)
            | ServiceError::Extension(_) => Self::failed(error.to_string()),
            _ => Self::usage(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_json_has_one_service_on_each_line() {
        let view = ServicesView {
            services: vec![
                UpRow {
                    service: "a".to_owned(),
                    address: Some("http://localhost:20417".to_owned()),
                    state: "ready".to_owned(),
                },
                UpRow {
                    service: "db".to_owned(),
                    address: None,
                    state: "starting".to_owned(),
                },
            ],
        };
        assert_eq!(
            json(&view),
            "{\"services\": [\n  {\"service\":\"a\",\"address\":\"http://localhost:20417\",\"state\":\"ready\"},\n  {\"service\":\"db\",\"address\":null,\"state\":\"starting\"}\n]}\n"
        );
        let empty: ServicesView<UpRow> = ServicesView {
            services: Vec::new(),
        };
        assert_eq!(json(&empty), "{\"services\": []}\n");
    }
}
