//! The stand-ins of `railway` and `docker`, and a simulated Railway API.
//! They belong to step D3, part E4.
//!
//! The simulated Railway serves one GraphQL address for the whole test
//! process. Each repository of a test has its own project token, so its
//! services and deploys are its own. Each deploy is healthy at once.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::thread;

use serde_json::{Value, json};

/// The programs.
pub(super) const PROGRAMS: &[&str] = &["railway", "docker"];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[];

/// `docker buildx build` writes the file of `--metadata-file`, with an
/// image digest made from the tag, as a push does.
pub(super) const BEHAVIOUR: &str = r#"if [ "$program $1 $2" = "docker buildx build" ]; then
  tag=""
  metadata=""
  previous=""
  for word in "$@"; do
    [ "$previous" = "--tag" ] && tag="$word"
    [ "$previous" = "--metadata-file" ] && metadata="$word"
    previous="$word"
  done
  digest="$(printf '%s' "$tag" | shasum -a 256 | cut -d ' ' -f 1)"
  printf '{"containerimage.digest": "sha256:%s"}\n' "$digest" > "$metadata"
  echo "docker pushes $tag (in $here)" >> "$log"
fi
"#;

/// The services of the Railway project of each token.
const SERVICES: [&str; 3] = ["a", "b", "acme-api"];

/// What the simulated Railway holds for one token.
#[derive(Default)]
struct Project {
    /// The image of each service, by its id.
    images: BTreeMap<String, String>,
    /// The newest deploy of each service, by its id.
    latest: BTreeMap<String, String>,
    /// How many deploys it started.
    deploys: usize,
}

/// The variables that send the deploys of the repository in `folder` to
/// the simulated Railway: its address, and a project token of its own.
pub(crate) fn variables(folder: &Path) -> [(&'static str, String); 2] {
    [
        ("RAILWAY_API_URL", address().to_owned()),
        ("RAILWAY_TOKEN", folder.display().to_string()),
    ]
}

/// The address of the simulated Railway, which starts the first time.
fn address() -> &'static str {
    static ADDRESS: OnceLock<String> = OnceLock::new();
    ADDRESS.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a local port is free");
        let address = format!(
            "http://{}/graphql/v2",
            listener.local_addr().expect("the port has an address")
        );
        let projects: Mutex<BTreeMap<String, Project>> = Mutex::default();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(stream, &projects);
            }
        });
        address
    })
}

/// Answers one connection.
fn serve(stream: TcpStream, projects: &Mutex<BTreeMap<String, Project>>) {
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut length = 0;
    let mut token = String::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            } else if name.eq_ignore_ascii_case("project-access-token") {
                value.trim().clone_into(&mut token);
            }
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let data = {
        let mut projects = projects
            .lock()
            .expect("the simulated Railway never panics while it holds its state");
        let project = projects.entry(token).or_default();
        answer(
            project,
            body["query"].as_str().unwrap_or_default(),
            &body["variables"],
        )
    };
    let answer = json!({ "data": data }).to_string();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    let mut stream = stream;
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(answer.as_bytes());
}

/// The `data` of the answer to `query`, by the first field that it asks
/// for.
fn answer(project: &mut Project, query: &str, variables: &Value) -> Value {
    let field = query
        .split_once('{')
        .map_or("", |(_, rest)| rest)
        .trim_start()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .next()
        .unwrap_or_default();
    let service = variables["s"].as_str().unwrap_or_default();
    match field {
        "projectToken" => json!({ "projectToken": {
            "projectId": "acme", "environmentId": "environment", "environment": { "name": "environment" }
        }}),
        "project" => {
            let edges: Vec<Value> = SERVICES
                .iter()
                .map(|name| json!({ "node": { "id": name, "name": name } }))
                .collect();
            json!({ "project": { "services": { "edges": edges } } })
        }
        "serviceInstance" => json!({ "serviceInstance": {
            "healthcheckTimeout": 30,
            "source": { "image": project.images.get(service) },
            "latestDeployment": project.latest.get(service).map(|id| json!({ "id": id, "status": "SUCCESS" })),
        }}),
        "environmentPatchCommit" => {
            for (id, settings) in variables["p"]["services"].as_object().into_iter().flatten() {
                if let Some(image) = settings["source"]["image"].as_str() {
                    project.images.insert(id.clone(), image.to_owned());
                }
            }
            json!({ "environmentPatchCommit": "patched" })
        }
        "serviceInstanceDeployV2" => {
            project.deploys += 1;
            let id = format!("deploy-{}", project.deploys);
            project.latest.insert(service.to_owned(), id.clone());
            json!({ "serviceInstanceDeployV2": id })
        }
        "deployment" => json!({ "deployment": { "status": "SUCCESS" } }),
        _ => Value::Null,
    }
}
