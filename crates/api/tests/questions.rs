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
        "verify-question" => include_str!("golden/verify-question.json"),
        "verify-answer" => include_str!("golden/verify-answer.json"),
        _ => panic!("no golden file {name}"),
    };
    text.trim_end().to_owned()
}

fn root() -> PathBuf {
    PathBuf::from("/work/acme")
}

fn project_a() -> FoundProject {
    FoundProject {
        path: "a".to_owned(),
        workspace: "a".to_owned(),
        needs: vec![FoundLink {
            path: "d".to_owned(),
            from: "a/pyproject.toml".to_owned(),
            only_tests: false,
        }],
        locked: None,
        failure: None,
    }
}

fn run_question() -> RunQuestion {
    RunQuestion {
        root: root(),
        context: root(),
        project: project_c(),
        environment: "qa".to_owned(),
        from: Some("8d2c7f0".parse().expect("a commit")),
        build: Build {
            project: "c".to_owned(),
            commit: "3e1f0c2".parse().expect("a commit"),
            digest: "5b0e9c".to_owned(),
            keep: vec!["c/dist".to_owned()],
            image: None,
        },
        files: PathBuf::from("/home/user/.urepo/cache/builds/5b0e9c"),
    }
}

fn project_c() -> ProjectPlace {
    ProjectPlace {
        name: "c".to_owned(),
        path: "c".to_owned(),
        settings: std::collections::BTreeMap::new(),
        outputs: std::collections::BTreeMap::new(),
        secrets: Vec::new(),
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
                files: vec!["pyproject.toml".to_owned(), "uv.lock".to_owned()],
                lockfile: Some("uv.lock".to_owned()),
                stub: Vec::new(),
                empty: Vec::new(),
                keep: vec!["~/.cache/uv".to_owned()],
                install: Some("uv sync --frozen".to_owned()),
                made: vec![".venv".to_owned()],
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
                after: vec!["^test".to_owned()],
                outputs: Vec::new(),
                from: "python".to_owned(),
                tools: vec!["python".to_owned(), "uv".to_owned()],
                together: None,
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
            context: root(),
            project: project_c(),
            commit: "3e1f0c2".parse().unwrap(),
            environment: None,
            registry: Some("ghcr.io/acme/acme/c".to_owned()),
            registry_login: None,
        }),
    );
    assert_answer(
        "build-answer",
        BuildAnswer {
            keep: vec!["c/dist".to_owned()],
            image: None,
        },
    );
}

#[test]
fn run() {
    assert_question("run-question", Question::Run(run_question()));
    assert_answer("run-answer", RunAnswer {});
}

#[test]
fn verify() {
    assert_question("verify-question", Question::Verify(run_question()));
    assert_answer("verify-answer", RunAnswer {});
}

#[test]
fn an_answer_of_this_version_or_an_older_one_is_read() {
    for version in 1..=VERSION {
        let text = format!(r#"{{"version": {version}, "keep": ["c/dist"], "image": null}}"#);
        assert!(Answered::<BuildAnswer>::read(&text).is_ok(), "{version}");
    }
}

#[test]
fn an_answer_of_a_newer_version_or_of_none_is_refused() {
    for found in [0, VERSION + 1] {
        let text = format!(r#"{{"version": {found}, "keep": [], "image": null}}"#);
        assert_eq!(
            Answered::<BuildAnswer>::read(&text),
            Err(QuestionError::Version { found })
        );
    }
    assert!(matches!(
        Answered::<BuildAnswer>::read(r#"{"keep": []}"#),
        Err(QuestionError::Malformed { .. })
    ));
}
