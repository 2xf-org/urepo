//! W17's acceptance: the full-screen view and `urepo ui` both show a running
//! task, its output and the release status, from one document, in the
//! simulated world.

use std::sync::Mutex;
use std::time::Duration;

use futures::stream::{self, StreamExt as _};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::Value;
use urepo_core::model::TaskAddress;
use urepo_core::run::{RunObserver, TaskReport, TaskRunRequest};
use urepo_sys::sim::{Behaviour, World};
use urepo_sys::{Method, Request, Stream};

use crate::context::Context;
use crate::flags::Flags;
use crate::panes::{self, Document, Recorder, ReleasePane, fixture};
use crate::screen::{self, Key, State};
use crate::ui;

/// A workspace of one project, `app`, with a `build` task that writes two
/// lines in two hundred milliseconds, and a root file that enables GitHub
/// with an environment, so that the release status needs a token.
fn world() -> World {
    let mut world = World::new(7);
    world.set_current_folder("/work");
    world.set_home_folder("/home/user");
    for (path, text) in [
        (
            ".urepo/urepo.toml",
            "[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = [\"github\"]\n\n[environment.dev]\nsource = \"main\"\nauto = true\n",
        ),
        (
            "app/urepo.toml",
            "[project]\nname = \"app\"\n\n[task.build]\nrun = \"build app\"\ninputs = [\"in.txt\"]\n",
        ),
        ("app/in.txt", "one\n"),
    ] {
        world.files_mut().write(format!("/work/{path}"), text);
    }
    world.process(|invocation| (invocation.command.program == "git").then(|| Behaviour::exit(0)));
    world.process(|invocation| {
        (invocation.script() == Some("build app")).then(|| {
            Behaviour::exit(0)
                .stdout("compiling app\nlinked app\n")
                .lasting(Duration::from_millis(200))
        })
    });
    world
}

/// What both views showed at one moment.
struct Seen {
    screen: String,
    json: Value,
}

/// An observer that fills the document and, each time the task writes,
/// renders the document to the terminal's buffer and to the JSON of `urepo ui`.
struct Probe<'recorder> {
    recorder: &'recorder Recorder,
    seen: Mutex<Vec<Seen>>,
}

impl RunObserver for Probe<'_> {
    fn started(&self, task: &TaskAddress, key: &urepo_core::key::Key) {
        self.recorder.started(task, key);
    }

    fn output(&self, task: &TaskAddress, stream: Stream, bytes: &[u8]) {
        self.recorder.output(task, stream, bytes);
        let seen = self.recorder.with(|document| Seen {
            screen: draw(document),
            json: serve(document),
        });
        self.seen.lock().unwrap().push(seen);
    }

    fn settled(&self, report: &TaskReport) {
        self.recorder.settled(report);
    }
}

fn draw(document: &Document) -> String {
    let mut state = State::new();
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    terminal
        .draw(|frame| screen::draw::draw(frame, document, &mut state))
        .unwrap();
    screen::draw::buffer_text(terminal.backend().buffer())
}

fn serve(document: &Document) -> Value {
    let request = Request {
        method: Method::Get,
        url: "/document.json".to_owned(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let response = ui::respond(document, &request);
    assert_eq!(response.status, 200);
    serde_json::from_slice(&response.body).unwrap()
}

#[test]
fn both_views_show_a_running_task_its_output_and_the_release_rows_from_one_document() {
    let mut world = world();
    let seen = world
        .run(async |sys| {
            let context = Context::new(sys, Flags::default()).unwrap();
            let scheduler = context.scheduler().await.unwrap();
            let rows = panes::states(&scheduler, sys, context.folder())
                .await
                .unwrap();
            let recorder = Recorder::new(Document::new(rows));
            recorder.with(|document| {
                document.set_release(ReleasePane::Available {
                    status: fixture::release(),
                });
                document.begin_run();
            });
            let probe = Probe {
                recorder: &recorder,
                seen: Mutex::new(Vec::new()),
            };
            let tasks = [fixture::address("app:build")];
            let view = scheduler
                .run(sys, &tasks, &TaskRunRequest::default(), &probe)
                .await
                .unwrap();
            recorder.with(|document| document.end_run(Ok(&view)));
            let settled = recorder.with(|document| (draw(document), serve(document)));
            (probe.seen.into_inner().unwrap(), settled)
        })
        .finished()
        .expect("the run is not killed");
    let (seen, (settled_screen, settled_json)) = seen;

    let first = &seen[0];
    assert!(
        first.screen.contains("> app:build  running"),
        "{}",
        first.screen
    );
    assert!(first.screen.contains("compiling app"), "{}", first.screen);
    assert!(first.screen.contains("hub/api"), "{}", first.screen);
    assert!(first.screen.contains("window"), "{}", first.screen);
    assert_eq!(first.json["tasks"][0]["task"], "app:build");
    assert_eq!(first.json["tasks"][0]["running"], true);
    assert!(first.screen.contains("linked app"), "{}", first.screen);
    assert_eq!(
        first.json["tasks"][0]["output"],
        serde_json::json!(["compiling app", "linked app"])
    );
    assert_eq!(first.json["run"]["state"], "running");
    assert_eq!(first.json["release"]["state"], "available");
    assert_eq!(
        first.json["release"]["status"]["rows"][0]["project"],
        "hub/api"
    );

    assert!(
        settled_screen.contains("> app:build  ran"),
        "{settled_screen}"
    );
    assert_eq!(settled_json["tasks"][0]["running"], false);
    assert_eq!(settled_json["tasks"][0]["state"], "ran");
    assert_eq!(settled_json["run"]["outcome"], "succeeded");
}

#[test]
fn the_view_runs_the_selected_task_while_the_release_pane_says_what_it_lacks() {
    let mut world = world();
    let keys = [
        (Duration::from_millis(10), Key::Enter),
        (Duration::from_secs(2), Key::Char('q')),
    ];
    let screen = world
        .run(async |sys| {
            let context = Context::new(sys, Flags::default()).unwrap();
            let scheduler = context.scheduler().await.unwrap();
            let rows = panes::states(&scheduler, sys, context.folder())
                .await
                .unwrap();
            let recorder = Recorder::new(Document::new(rows));
            let pressed = stream::unfold(0_usize, |index| async move {
                let (wait, key) = *keys.get(index)?;
                sys.sleep(wait).await;
                Some((key, index + 1))
            })
            .boxed_local();
            let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
            screen::follow(&mut terminal, pressed, &context, scheduler, &recorder)
                .await
                .unwrap();
            screen::draw::buffer_text(terminal.backend().buffer())
        })
        .finished()
        .expect("the run is not killed");
    assert!(screen.contains("> app:build  current"), "{screen}");
    assert!(screen.contains("compiling app"), "{screen}");
    assert!(screen.contains("linked app"), "{screen}");
    assert!(screen.contains("GITHUB_TOKEN"), "{screen}");
    assert!(screen.contains("last run succeeded"), "{screen}");
}
