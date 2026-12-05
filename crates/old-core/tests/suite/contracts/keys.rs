//! `golden/keys.txt`: the key of every task of the `atlas` fixture on two
//! platforms, with the document it hashes. A change to how a workspace
//! becomes a key document, to the inputs digest or to the outputs archive
//! changes every store's keys; this table fails on it and says which field
//! moved.

use std::fmt::Write as _;
use std::sync::Arc;

use serde_json::Value;
use urepo_old_core::key::Key;
use urepo_old_core::model::Hash;
use urepo_old_core::run::TaskWhyView;
use urepo_sys::Platform;
use urepo_sys::sim::World;

use crate::support::atlas::{self, LINUX, MACOS, TASKS};
use crate::support::golden;
use crate::support::world::{self, ROOT};

/// `value` as canonical JSON: keys sorted by their bytes, no white space.
pub(crate) fn canonical(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", items.join(","))
        }
        Value::Object(fields) => {
            let mut sorted: Vec<(&String, &Value)> = fields.iter().collect();
            sorted.sort_by(|(left, _), (right, _)| left.as_bytes().cmp(right.as_bytes()));
            let fields: Vec<String> = sorted
                .into_iter()
                .map(|(name, field)| format!("{}:{}", Value::from(name.as_str()), canonical(field)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        _ => value.to_string(),
    }
}

fn why(world: &mut World, task: &str) -> TaskWhyView {
    world::finished(world.run(async |sys| {
        let loaded = atlas::load(sys).await?;
        let store = loaded.store(sys)?;
        loaded.scheduler(&store).task_why(sys, task).await
    }))
}

/// The table of one platform: every task after every runnable task ran.
fn table(platform: Platform) -> String {
    let mut world = atlas::world(1, platform, Arc::default());
    atlas::run_all(&mut world);
    let mut text = String::new();
    for task in TASKS {
        let view = why(&mut world, task);
        let key = view
            .key
            .map_or_else(|| "none".to_owned(), |key| key.to_string());
        writeln!(text, "## {task} {platform}").expect("a string");
        writeln!(text, "key       {key}").expect("a string");
        let state = serde_json::to_string(&view.state).expect("JSON");
        let reason = serde_json::to_string(&view.reason).expect("JSON");
        writeln!(text, "state     {state} {reason}").expect("a string");
        let (project, name) = task.rsplit_once(':').expect("an address");
        let path = format!("{ROOT}/.urepo/local/keys/{project}/{name}.json");
        let Some(bytes) = world.files().read(&path).map(<[u8]>::to_vec) else {
            writeln!(text, "document  none\n").expect("a string");
            continue;
        };
        let last: Value = serde_json::from_slice(&bytes).expect("the last key is JSON");
        let document = canonical(&last["document"]);
        let hashed = Key::from_hash(Hash::of(document.as_bytes()));
        assert_eq!(
            last["key"].as_str(),
            Some(hashed.to_string().as_str()),
            "the key of {task} is the hash of its canonical document"
        );
        assert_eq!(
            view.key,
            Some(hashed),
            "why and the last run agree on {task}"
        );
        writeln!(text, "document  {document}").expect("a string");
        for file in last["files"].as_array().expect("a list of files") {
            let executable = if file["executable"] == Value::Bool(true) {
                "x"
            } else {
                "-"
            };
            writeln!(
                text,
                "file      {executable} {} {}",
                file["hash"].as_str().expect("a hash"),
                file["path"].as_str().expect("a path"),
            )
            .expect("a string");
        }
        writeln!(text, "values    {}\n", canonical(&last["values"])).expect("a string");
    }
    text
}

#[test]
fn the_key_of_every_task_on_two_platforms() {
    let text = format!("{}{}", table(LINUX), table(MACOS));
    golden::assert_golden("keys.txt", &text);
}
