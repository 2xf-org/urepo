//! JSON request and answer messages exchanged with extensions.
//!
//! A request is one JSON document with `v` and `ask`; its answer is one JSON
//! document with `v`. Paths are relative to the workspace root and written
//! with `/`. An unnamed instance is written `""`. A message whose `v` is not
//! 1, or an answer with a key this version does not know, is refused.

use std::collections::BTreeMap;
use std::fmt::{self, Display};

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

use crate::config::TaskTable;
use crate::model::{
    Commit, EnvironmentName, ImageName, InstanceName, ProjectName, TaskAddress, TaskName,
};

/// The `v` of every message. Version 1 is the only one; any other number is
/// refused when a message is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MessageVersion;

impl MessageVersion {
    /// The number written in `v`.
    pub const NUMBER: u64 = 1;
}

impl Serialize for MessageVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(Self::NUMBER)
    }
}

impl<'de> Deserialize<'de> for MessageVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = u64::deserialize(deserializer)?;
        if number == Self::NUMBER {
            Ok(Self)
        } else {
            Err(de::Error::custom(format!(
                "message version {number} is unknown; this urepo reads version {}",
                Self::NUMBER
            )))
        }
    }
}

/// One of the seven questions urepo asks an extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Question {
    /// Projects, the edges between them, and the files read to find them.
    Discover,
    /// The tasks of one project.
    Tasks,
    /// Extra files and values for the key of one task.
    Inputs,
    /// The instances of a project in an environment.
    Instances,
    /// The commit live for one instance.
    Current,
    /// The steps a release would take, for display.
    Plan,
    /// Carries out the release of one instance.
    Apply,
}

impl Question {
    /// All seven extension questions in canonical order.
    pub const ALL: [Self; 7] = [
        Self::Discover,
        Self::Tasks,
        Self::Inputs,
        Self::Instances,
        Self::Current,
        Self::Plan,
        Self::Apply,
    ];

    /// The question as `ask` writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discover => "discover",
            Self::Tasks => "tasks",
            Self::Inputs => "inputs",
            Self::Instances => "instances",
            Self::Current => "current",
            Self::Plan => "plan",
            Self::Apply => "apply",
        }
    }
}

impl Display for Question {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A request, as a local extension's command reads it on its standard input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Request {
    /// `discover`.
    Discover(DiscoverRequest),
    /// `tasks`.
    Tasks(TasksRequest),
    /// `inputs`.
    Inputs(InputsRequest),
    /// `instances`.
    Instances(InstancesRequest),
    /// `current`.
    Current(CurrentRequest),
    /// `plan`.
    Plan(PlanRequest),
    /// `apply`.
    Apply(ApplyRequest),
}

impl Request {
    /// The question the request asks.
    #[must_use]
    pub const fn question(&self) -> Question {
        match self {
            Self::Discover(_) => Question::Discover,
            Self::Tasks(_) => Question::Tasks,
            Self::Inputs(_) => Question::Inputs,
            Self::Instances(_) => Question::Instances,
            Self::Current(_) => Question::Current,
            Self::Plan(_) => Question::Plan,
            Self::Apply(_) => Question::Apply,
        }
    }
}

/// `discover`: which projects are under the workspace root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoverRequest {
    /// The version.
    pub v: MessageVersion,
    /// The absolute workspace root.
    pub root: String,
}

/// The answer to `discover`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoverAnswer {
    /// The version.
    pub v: MessageVersion,
    /// The files read to find the projects; the answer is reused while they
    /// are unchanged.
    pub read: Vec<String>,
    /// The projects found.
    pub projects: Vec<DiscoveredProject>,
}

/// One project of a `discover` answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveredProject {
    /// The project's folder.
    pub path: String,
    /// The folders of the projects it depends on, from its manifest.
    pub depends: Vec<String>,
    /// Tasks of other projects, named by folder, that every task this
    /// extension supplies for this project waits for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<ProjectTask>,
}

/// A task of another project named by folder, before the graph maps folders
/// to project names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTask {
    /// The project's folder, relative to the workspace root.
    pub project: String,
    /// The task's name in that project.
    pub task: TaskName,
}

/// `tasks`: the tasks of one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TasksRequest {
    /// The version.
    pub v: MessageVersion,
    /// The project's folder, as `discover` reported it.
    pub project: String,
}

/// The answer to `tasks`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TasksAnswer {
    /// The version.
    pub v: MessageVersion,
    /// The tasks, each with the keys of `[task.N]`.
    pub tasks: BTreeMap<TaskName, TaskTable>,
}

/// `inputs`: extra inputs of one task's key.
///
/// The request carries `project`, the project's workspace-relative folder,
/// because `roots` or `[project] name` can cause the project name to differ
/// from the folder containing its manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputsRequest {
    /// The version.
    pub v: MessageVersion,
    /// The task.
    pub task: TaskAddress,
    /// The folder of the task's project, as `discover` reported it.
    pub project: String,
}

/// The answer to `inputs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputsAnswer {
    /// The version.
    pub v: MessageVersion,
    /// Files whose contents join the key. A folder adds every file of its
    /// tree.
    pub files: Vec<String>,
    /// Values that join the key, by name.
    pub values: BTreeMap<String, String>,
    /// Paths relative to the workspace root that must exist on disk for a
    /// store record to satisfy this task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub present: Vec<String>,
}

/// `instances`: the instances of a project in an environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstancesRequest {
    /// The version.
    pub v: MessageVersion,
    /// The project.
    pub project: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
}

/// The answer to `instances`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstancesAnswer {
    /// The version.
    pub v: MessageVersion,
    /// The instances.
    pub instances: Vec<InstanceName>,
}

/// `current`: the commit live for one instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurrentRequest {
    /// The version.
    pub v: MessageVersion,
    /// The project.
    pub project: ProjectName,
    /// The workspace root of the checkout the release runs in, as an absolute
    /// path: the target commit's tree for `plan` and `apply`, and the
    /// workspace itself for `current`.
    pub root: String,
    /// The project's folder, relative to `root`, `.` for the root.
    pub path: String,
    /// The environment.
    pub environment: EnvironmentName,
    /// The instance, `None` for the unnamed one.
    #[serde(serialize_with = "write_instance", deserialize_with = "read_instance")]
    pub instance: Option<InstanceName>,
}

/// The answer to `current`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurrentAnswer {
    /// The version.
    pub v: MessageVersion,
    /// The live commit, or `null` when nothing is live.
    pub commit: Option<Commit>,
}

/// `plan`: the steps a release from one commit to another would take.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRequest {
    /// The version.
    pub v: MessageVersion,
    /// The project.
    pub project: ProjectName,
    /// The workspace root of the checkout the release runs in, as an absolute
    /// path: the target commit's tree for `plan` and `apply`, and the
    /// workspace itself for `current`.
    pub root: String,
    /// The project's folder, relative to `root`, `.` for the root.
    pub path: String,
    /// The environment.
    pub environment: EnvironmentName,
    /// The instance, `None` for the unnamed one.
    #[serde(serialize_with = "write_instance", deserialize_with = "read_instance")]
    pub instance: Option<InstanceName>,
    /// The live commit, or `null` when nothing is live.
    pub from: Option<Commit>,
    /// The target commit.
    pub to: Commit,
}

/// The answer to `plan`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanAnswer {
    /// The version.
    pub v: MessageVersion,
    /// The steps, in order.
    pub steps: Vec<Step>,
}

/// One step of a plan, for display.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// What the step acts on, such as `Hub Backend`.
    pub on: String,
    /// What it does, such as `change` or `run`.
    #[serde(rename = "do")]
    pub action: String,
    /// What it changes or runs, such as `image`.
    pub what: String,
    /// How it is undone, such as `previous image`, or `none`.
    pub undo: String,
}

/// `apply`: release one instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyRequest {
    /// The version.
    pub v: MessageVersion,
    /// The project.
    pub project: ProjectName,
    /// The workspace root of the checkout the release runs in, as an absolute
    /// path: the target commit's tree for `plan` and `apply`, and the
    /// workspace itself for `current`.
    pub root: String,
    /// The project's folder, relative to `root`, `.` for the root.
    pub path: String,
    /// The environment.
    pub environment: EnvironmentName,
    /// The instance, `None` for the unnamed one.
    #[serde(serialize_with = "write_instance", deserialize_with = "read_instance")]
    pub instance: Option<InstanceName>,
    /// The commit to release.
    pub commit: Commit,
    /// The digest of each image recorded under `trusted` for the commit.
    pub images: BTreeMap<ImageName, String>,
}

/// The answer to `apply`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyAnswer {
    /// The version.
    pub v: MessageVersion,
    /// Whether the instance was released.
    pub ok: bool,
}

/// Writes an instance, or `""` for the unnamed one.
#[expect(
    clippy::ref_option,
    reason = "serde's `serialize_with` passes `&Option<T>`"
)]
fn write_instance<S: Serializer>(
    instance: &Option<InstanceName>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(instance.as_ref().map_or("", InstanceName::as_str))
}

/// Reads an instance, where `""` is the unnamed one.
fn read_instance<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<InstanceName>, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text.is_empty() {
        Ok(None)
    } else {
        text.parse().map(Some).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    use super::*;

    /// Reads `text` as `T`, and checks that `T` writes the same JSON back.
    fn round_trip<T: Serialize + DeserializeOwned>(text: &str) -> T {
        let message: T = serde_json::from_str(text).unwrap();
        let expected: Value = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_value(&message).unwrap(), expected);
        message
    }

    #[test]
    fn discover_reads_listing_13() {
        let request: Request = round_trip(r#"{"v":1,"ask":"discover","root":"/work/cloud"}"#);
        assert_eq!(request.question(), Question::Discover);
        let answer: DiscoverAnswer = round_trip(
            r#"{"v":1,"read":["Cargo.toml","Cargo.lock"],
                "projects":[{"path":"packages/core","depends":[]}]}"#,
        );
        assert_eq!(answer.projects[0].path, "packages/core");
    }

    #[test]
    fn tasks_reads_listing_13() {
        let request: Request = round_trip(r#"{"v":1,"ask":"tasks","project":"packages/core"}"#);
        assert_eq!(request.question(), Question::Tasks);
        let answer: TasksAnswer = round_trip(
            r#"{"v":1,"tasks":{"test":{"run":["cargo test -p core"],
                "inputs":[".","^"],"outputs":[]}}}"#,
        );
        let test: TaskName = "test".parse().unwrap();
        assert_eq!(answer.tasks[&test].run, ["cargo test -p core"]);
    }

    #[test]
    fn inputs_reads_listing_13() {
        let text = r#"{"v":1,"ask":"inputs","task":"core:test","project":"packages/core"}"#;
        let request: Request = round_trip(text);
        assert_eq!(request.question(), Question::Inputs);
        let Request::Inputs(inputs) = request else {
            panic!("an inputs request");
        };
        assert_eq!(
            serde_json::to_string(&inputs).unwrap(),
            r#"{"v":1,"task":"core:test","project":"packages/core"}"#,
            "the listing's request with one key more, `project`"
        );
        let answer: InputsAnswer =
            round_trip(r#"{"v":1,"files":["Cargo.lock"],"values":{"features":"a,b"}}"#);
        assert_eq!(answer.values["features"], "a,b");
    }

    #[test]
    fn instances_reads_listing_13() {
        let request: Request = round_trip(
            r#"{"v":1,"ask":"instances","project":"portal",
                "environment":"prod"}"#,
        );
        assert_eq!(request.question(), Question::Instances);
        let answer: InstancesAnswer =
            round_trip(r#"{"v":1,"instances":["demo","clinic-a","clinic-b"]}"#);
        assert_eq!(answer.instances.len(), 3);
    }

    #[test]
    fn current_reads_listing_13() {
        let request: Request = round_trip(
            r#"{"v":1,"ask":"current","project":"hub","root":"/work/cloud",
                "path":"apps/hub","environment":"prod","instance":""}"#,
        );
        let Request::Current(current) = request else {
            panic!("a current request reads as {request:?}");
        };
        assert_eq!(current.instance, None);
        assert_eq!(
            (current.root.as_str(), current.path.as_str()),
            ("/work/cloud", "apps/hub")
        );
        let answer: CurrentAnswer = round_trip(r#"{"v":1,"commit":"5b02a91c77e0"}"#);
        assert_eq!(answer.commit.unwrap().as_str(), "5b02a91c77e0");
    }

    #[test]
    fn plan_reads_listing_13() {
        let request: Request = round_trip(
            r#"{"v":1,"ask":"plan","project":"hub","root":"/tmp/release/cloud",
                "path":"apps/hub","environment":"prod",
                "instance":"","from":"5b02a91c77e0","to":"7c1e0d4a9b1f"}"#,
        );
        assert_eq!(request.question(), Question::Plan);
        let answer: PlanAnswer = round_trip(
            r#"{"v":1,"steps":[{"on":"Hub Backend","do":"change",
                "what":"image","undo":"previous image"},
                {"on":"Hub Backend","do":"run",
                "what":"2 migrations","undo":"none"}]}"#,
        );
        assert_eq!(answer.steps[1].action, "run");
    }

    #[test]
    fn apply_reads_listing_13() {
        let request: Request = round_trip(
            r#"{"v":1,"ask":"apply","project":"hub","root":"/tmp/release/cloud",
                "path":"apps/hub","environment":"prod",
                "instance":"","commit":"7c1e0d4a9b1f",
                "images":{"api":"sha256:41d7..."}}"#,
        );
        assert_eq!(request.question(), Question::Apply);
        let answer: ApplyAnswer = round_trip(r#"{"v":1,"ok":true}"#);
        assert!(answer.ok);
    }

    #[test]
    fn a_message_of_an_unknown_version_is_refused() {
        let error = serde_json::from_value::<ApplyAnswer>(json!({"v": 2, "ok": true})).unwrap_err();
        assert!(
            error.to_string().contains("message version 2 is unknown"),
            "{error}"
        );
        assert!(serde_json::from_value::<ApplyAnswer>(json!({"ok": true})).is_err());
        let request = json!({"v": 2, "ask": "discover", "root": "/work"});
        assert!(serde_json::from_value::<Request>(request).is_err());
    }

    #[test]
    fn an_answer_with_an_unknown_key_is_refused() {
        let answer = json!({"v": 1, "ok": true, "extra": 1});
        assert!(serde_json::from_value::<ApplyAnswer>(answer).is_err());
        let task = json!({"v": 1, "tasks": {"test": {"run": "make", "runs": "make"}}});
        assert!(serde_json::from_value::<TasksAnswer>(task).is_err());
    }

    #[test]
    fn a_named_instance_is_written_by_name() {
        let request = Request::Current(CurrentRequest {
            v: MessageVersion,
            project: "portal".parse().unwrap(),
            root: "/work".to_owned(),
            path: "portal".to_owned(),
            environment: "prod".parse().unwrap(),
            instance: Some("clinic-a".parse().unwrap()),
        });
        let written = serde_json::to_value(&request).unwrap();
        assert_eq!(written["instance"], "clinic-a");
        assert_eq!(written["ask"], "current");
    }
}
