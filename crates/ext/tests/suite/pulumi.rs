//! The `pulumi` extension, against a simulated `pulumi` command that answers
//! as the real one does with a self-managed backend.

use std::sync::{Arc, Mutex};

use urepo_core::extension::{
    ApplyRequest, CurrentRequest, Extension, ExtensionError, MessageVersion, PlanRequest,
};
use urepo_ext::Pulumi;
use urepo_sys::sim::{Behaviour, World};

/// The checkout the requests name, and the project's folder in it.
const ROOT: &str = "/trees/1/work";
const FOLDER: &str = "/trees/1/work/apps/site/infra";

/// What `pulumi stack ls --json` prints for a backend holding `dev`.
const STACKS: &str = r#"[{"name":"dev","current":true,"resourceCount":3}]"#;

/// What `pulumi preview --json` prints: the stack itself, one resource that
/// stays, one to create and one to replace.
const PREVIEW: &str = r#"{"steps":[
  {"op":"update","urn":"urn:pulumi:dev::site::pulumi:pulumi:Stack::site-dev"},
  {"op":"same","urn":"urn:pulumi:dev::site::cloudflare:index/zone:Zone::main"},
  {"op":"create","urn":"urn:pulumi:dev::site::cloudflare:index/dnsRecord:DnsRecord::www"},
  {"op":"replace","urn":"urn:pulumi:dev::site::cloudflare:index/pagesProject:PagesProject::site"}
],"changeSummary":{"create":1,"replace":1,"same":1}}"#;

/// The `pulumi` command lines the world ran, each with its folder.
type Ran = Arc<Mutex<Vec<String>>>;

/// A world whose `pulumi` answers with `answer` for its arguments, or fails
/// when `answer` gives `None`, and records each command line it ran.
fn world(answer: impl Fn(&[String]) -> Option<String> + Send + 'static) -> (World, Ran) {
    let ran: Ran = Arc::default();
    let mut world = World::new(3);
    world.set_variable("PULUMI_BACKEND_URL", "s3://state");
    let log = Arc::clone(&ran);
    world.process(move |invocation| {
        if invocation.command.program != "pulumi" {
            return None;
        }
        let arguments = &invocation.command.arguments;
        log.lock().expect("no handler panicked").push(format!(
            "{}: {}",
            invocation.folder().display(),
            arguments.join(" ")
        ));
        let skipped = invocation.variable("PULUMI_SKIP_UPDATE_CHECK") == Some("true");
        let backend = invocation.variable("PULUMI_BACKEND_URL") == Some("s3://state");
        Some(match answer(arguments) {
            Some(stdout) if skipped && backend => Behaviour::exit(0).stdout(stdout),
            Some(_) => Behaviour::exit(1).stderr("the variables did not reach pulumi"),
            None => Behaviour::exit(255).stderr("error: the update failed"),
        })
    });
    (world, ran)
}

fn ran(ran: &Ran) -> Vec<String> {
    ran.lock().expect("no handler panicked").clone()
}

fn current(environment: &str) -> CurrentRequest {
    CurrentRequest {
        v: MessageVersion,
        project: "site/infra".parse().expect("a valid value"),
        root: ROOT.to_owned(),
        path: "apps/site/infra".to_owned(),
        environment: environment.parse().expect("a valid value"),
        instance: None,
    }
}

/// A stack the backend does not hold has no commit live, and nothing else
/// runs.
#[test]
fn a_stack_that_does_not_exist_has_no_commit() {
    let (mut world, log) = world(|arguments| {
        (arguments.join(" ") == "stack ls --json --non-interactive").then(|| STACKS.to_owned())
    });
    let request = current("prod");
    let answer = world
        .run(async |sys| Pulumi::new().current(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(answer.commit, None);
    assert_eq!(
        ran(&log),
        [format!("{FOLDER}: stack ls --json --non-interactive")]
    );
}

/// The commit live on a stack is the one its `urepo:commit` tag names.
#[test]
fn the_live_commit_is_the_stacks_tag() {
    let (mut world, _) = world(|arguments| match arguments.join(" ").as_str() {
        "stack ls --json --non-interactive" => Some(STACKS.to_owned()),
        "stack tag ls --stack dev --json --non-interactive" => {
            Some(r#"{"pulumi:project":"site","urepo:commit":"7c1e0d4a9b1f"}"#.to_owned())
        }
        _ => None,
    });
    let request = current("dev");
    let answer = world
        .run(async |sys| Pulumi::new().current(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(answer.commit.unwrap().as_str(), "7c1e0d4a9b1f");
}

/// A plan installs the program, selects the stack, and has one step for each
/// resource the preview changes, leaving out the stack itself.
#[test]
fn a_plan_has_a_step_for_each_resource_the_preview_changes() {
    let (mut world, log) = world(|arguments| match arguments.join(" ").as_str() {
        "install --non-interactive" | "stack select dev --create --non-interactive" => {
            Some(String::new())
        }
        "preview --stack dev --refresh --json --non-interactive" => Some(PREVIEW.to_owned()),
        _ => None,
    });
    let request = PlanRequest {
        v: MessageVersion,
        project: "site/infra".parse().expect("a valid value"),
        root: ROOT.to_owned(),
        path: "apps/site/infra".to_owned(),
        environment: "dev".parse().expect("a valid value"),
        instance: None,
        from: None,
        to: "7c1e0d4a9b1f".parse().unwrap(),
    };
    let answer = world
        .run(async |sys| Pulumi::new().plan(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    let steps: Vec<(&str, &str, &str, &str)> = answer
        .steps
        .iter()
        .map(|step| {
            (
                step.on.as_str(),
                step.action.as_str(),
                step.what.as_str(),
                step.undo.as_str(),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            (
                "www",
                "create",
                "cloudflare:index/dnsRecord:DnsRecord",
                "delete it"
            ),
            (
                "site",
                "replace",
                "cloudflare:index/pagesProject:PagesProject",
                "replace it again"
            ),
        ]
    );
    assert_eq!(ran(&log).len(), 3);
}

fn apply() -> ApplyRequest {
    ApplyRequest {
        v: MessageVersion,
        project: "site/infra".parse().expect("a valid value"),
        root: ROOT.to_owned(),
        path: "apps/site/infra".to_owned(),
        environment: "dev".parse().expect("a valid value"),
        instance: None,
        commit: "7c1e0d4a9b1f".parse().expect("a valid value"),
        images: Default::default(),
    }
}

/// An apply updates the stack in the project's folder of the checkout, then
/// tags it with the commit.
#[test]
fn an_apply_updates_the_stack_then_tags_it_with_the_commit() {
    let (mut world, log) = world(|_| Some(String::new()));
    let request = apply();
    let answer = world
        .run(async |sys| Pulumi::new().apply(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(answer.ok);
    assert_eq!(
        ran(&log),
        [
            format!("{FOLDER}: install --non-interactive"),
            format!("{FOLDER}: stack select dev --create --non-interactive"),
            format!(
                "{FOLDER}: up --stack dev --refresh --yes --skip-preview --message urepo releases 7c1e0d4a9b1f --non-interactive"
            ),
            format!(
                "{FOLDER}: stack tag set urepo:commit 7c1e0d4a9b1f --stack dev --non-interactive"
            ),
        ]
    );
}

/// A failed update fails the apply with what pulumi wrote, and leaves the tag
/// as it was.
#[test]
fn a_failed_update_fails_the_apply_and_leaves_the_tag() {
    let (mut world, log) = world(|arguments| (arguments[0] != "up").then(String::new));
    let request = apply();
    let error = world
        .run(async |sys| Pulumi::new().apply(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(matches!(error, ExtensionError::Failed { .. }), "{error}");
    assert!(error.to_string().contains("the update failed"), "{error}");
    assert!(ran(&log).iter().all(|line| !line.contains("tag set")));
}
