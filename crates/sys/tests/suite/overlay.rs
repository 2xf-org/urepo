//! `Overlay`: the answers it replaces, and every other call reaching the
//! world beneath it.

use std::path::Path;

use urepo_sys::sim::{Outcome, World};
use urepo_sys::{Method, Overlay, Request, Response, Sys};

fn world() -> World {
    let mut world = World::new(2);
    world.set_variable("PATH", "/usr/bin");
    world.set_variable("PEER", "beneath");
    world.attach_terminal(["yes"]);
    world
}

#[test]
fn a_replaced_answer_hides_the_one_beneath() {
    let outcome = world().run(async |sys| {
        let overlay = Overlay::new(sys)
            .with_variable("PEER", "abc")
            .with_variable("ADDED", "1");
        (
            overlay.variable("PEER"),
            overlay.variable("PATH"),
            overlay.variables(),
        )
    });
    let pairs = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    };
    assert_eq!(
        outcome,
        Outcome::Finished((
            Some("abc".to_owned()),
            Some("/usr/bin".to_owned()),
            pairs(&[("ADDED", "1"), ("PATH", "/usr/bin"), ("PEER", "abc")]),
        ))
    );
}

#[test]
fn an_unattended_world_has_no_terminal_and_reads_no_line() {
    let outcome = world().run(async |sys| {
        let unattended = Overlay::new(sys).unattended();
        let attended = Overlay::new(sys);
        (
            unattended.terminal(),
            unattended.read_line(),
            attended.terminal(),
            attended.read_line(),
        )
    });
    assert_eq!(
        outcome,
        Outcome::Finished((false, Ok(None), true, Ok(Some("yes".to_owned()))))
    );
}

#[test]
fn every_other_call_reaches_the_world_beneath() {
    let mut world = world();
    world.serve("https://api.test/", |_: &Request, _| Response {
        status: 204,
        headers: Vec::new(),
        body: Vec::new(),
    });
    let outcome = world.run(async |sys| {
        let overlay = Overlay::new(sys).with_variable("EXTRA", "1");
        overlay
            .write_new(Path::new("/work/a"), b"a")
            .expect("writes");
        let request = Request {
            method: Method::Get,
            url: "https://api.test/".to_owned(),
            headers: Vec::new(),
            body: Vec::new(),
        };
        overlay.http(request).await.map(|response| response.status)
    });
    assert_eq!(outcome, Outcome::Finished(Ok(204)));
    assert_eq!(world.files().read("/work/a"), Some(&b"a"[..]));
}
