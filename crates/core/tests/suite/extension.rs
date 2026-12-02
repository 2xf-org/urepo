//! An extension answers the questions it implements and replies `None` to
//! the rest, through `&dyn Extension`.

use crate::support::extension::FakeExtension;
use crate::support::world::in_world;
use urepo_core::extension::{
    DiscoverRequest, Extension, InstancesRequest, MessageVersion, Registry,
};

fn registry() -> Registry {
    let portals = FakeExtension::new("portals").instances(&["demo", "clinic-a"]);
    let enabled = ["portals".parse().expect("a valid name")];
    Registry::new(&enabled, vec![Box::new(portals)]).expect("the extension is available")
}

#[test]
fn an_extension_answers_the_questions_it_implements() {
    in_world(&[], async |sys| {
        let registry = registry();
        let extension: &dyn Extension = registry.iter().next().unwrap();
        let request = InstancesRequest {
            v: MessageVersion,
            project: "portal".parse().unwrap(),
            environment: "prod".parse().unwrap(),
        };
        let answer = extension.instances(sys, &request).await.unwrap().unwrap();
        let names: Vec<&str> = answer
            .instances
            .iter()
            .map(|instance| instance.as_str())
            .collect();
        assert_eq!(names, ["demo", "clinic-a"]);
    })
}

#[test]
fn a_question_an_extension_does_not_implement_replies_none() {
    in_world(&[], async |sys| {
        let registry = registry();
        let extension = registry.get(&"portals".parse().unwrap()).unwrap();
        let request = DiscoverRequest {
            v: MessageVersion,
            root: "/w".to_owned(),
        };
        assert_eq!(extension.discover(sys, &request).await.unwrap(), None);
    })
}
