//! The JSON of each question and each answer of the Language and Deploy
//! points, held by one golden file each in `tests/golden`.

use std::path::PathBuf;

use serde::Serialize;
use serde::de::DeserializeOwned;
use urepo_api::question::{Answered, Asked, Question, QuestionError, VERSION};
use urepo_api::{
    Build, BuildAnswer, BuildQuestion, FindAnswer, FindQuestion, FoundLink, FoundProject,
    FoundTask, ProjectPlace, RunAnswer, RunQuestion, TasksAnswer, TasksQuestion, Workspace,
};

/// The golden file `name`, as committed.
fn golden(name: &str) -> String {
    let text = match name {
        "find-question" => include_str!("golden/find-question.json"),
        "find-answer" => include_str!("golden/find-answer.json"),
        "tasks-question" => include_str!("golden/tasks-question.json"),
        "tasks-answer" => include_str!("golden/tasks-answer.json"),
        "build-question" => include_str!("golden/build-question.json"),
        "build-answer" => include_str!("golden/build-answer.json"),
        "run-question" => include_str!("golden/run-question.json"),
        "run-answer" => include_str!("golden/run-answer.json"),
        _ => panic!("no golden file {name}"),
    };
    text.trim_end().to_owned()
}

fn root() -> PathBuf {
    PathBuf::from("/work/acme")
}

fn project_a() -> FoundProject {
    FoundProject {
        name: "a".to_owned(),
        path: "a".to_owned(),
        workspace: "a".to_owned(),
        needs: vec![FoundLink {
            name: "d".to_owned(),
            from: "a/pyproject.toml".to_owned(),
        }],
        locked: None,
    }
}

fn project_c() -> ProjectPlace {
    ProjectPlace {
        name: "c".to_owned(),
        path: "c".to_owned(),
    }
}

/// Checks that `question` writes as the golden file `name`, and reads back.
fn assert_question(name: &str, question: Question) {
    let asked = Asked::new(question);
    let written = serde_json::to_string_pretty(&asked).expect("a question is JSON");
    assert_eq!(written, golden(name), "the JSON of {name}");
    let read: Asked = serde_json::from_str(&golden(name)).expect("the golden question reads");
    assert_eq!(read, asked);
}

/// Checks that `answer` writes as the golden file `name`, and reads back.
fn assert_answer<T>(name: &str, answer: T)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug + Clone,
{
    let written =
        serde_json::to_string_pretty(&Answered::new(answer.clone())).expect("an answer is JSON");
    assert_eq!(written, golden(name), "the JSON of {name}");
    assert_eq!(Answered::<T>::read(&golden(name)), Ok(answer));
}

#[test]
fn find() {
    assert_question(
        "find-question",
        Question::Find(FindQuestion {
            root: root(),
            folders: [".", "a", "b", "c", "d"].map(str::to_owned).to_vec(),
        }),
    );
    assert_answer(
        "find-answer",
        FindAnswer {
            workspaces: vec![Workspace {
                path: "a".to_owned(),
                files: vec!["pyproject.toml".to_owned()],
                stub: Vec::new(),
                keep: vec!["~/.cache/uv".to_owned()],
            }],
            projects: vec![project_a()],
            read: vec!["a/pyproject.toml".to_owned()],
        },
    );
}

#[test]
fn tasks() {
    assert_question(
        "tasks-question",
        Question::Tasks(TasksQuestion {
            root: root(),
            project: project_a(),
        }),
    );
    assert_answer(
        "tasks-answer",
        TasksAnswer {
            tasks: vec![FoundTask {
                name: "test".to_owned(),
                run: vec!["uv run --locked pytest".to_owned()],
                from: "python".to_owned(),
            }],
        },
    );
}

#[test]
fn build() {
    assert_question(
        "build-question",
        Question::Build(BuildQuestion {
            root: root(),
            project: project_c(),
            commit: "3e1f0c2".parse().unwrap(),
        }),
    );
    assert_answer(
        "build-answer",
        BuildAnswer {
            keep: vec!["c/dist".to_owned()],
        },
    );
}

#[test]
fn run() {
    assert_question(
        "run-question",
        Question::Run(RunQuestion {
            root: root(),
            project: project_c(),
            environment: "qa".to_owned(),
            from: Some("8d2c7f0".parse().unwrap()),
            build: Build {
                project: "c".to_owned(),
                commit: "3e1f0c2".parse().unwrap(),
                digest: "5b0e9c".to_owned(),
                keep: vec!["c/dist".to_owned()],
            },
            files: PathBuf::from("/home/user/.urepo/cache/builds/5b0e9c"),
        }),
    );
    assert_answer("run-answer", RunAnswer {});
}

#[test]
fn an_answer_of_another_version_is_refused() {
    let text = format!(r#"{{"version": {}, "keep": []}}"#, VERSION + 1);
    assert_eq!(
        Answered::<BuildAnswer>::read(&text),
        Err(QuestionError::Version { found: VERSION + 1 })
    );
    assert!(matches!(
        Answered::<BuildAnswer>::read(r#"{"keep": []}"#),
        Err(QuestionError::Malformed { .. })
    ));
}
