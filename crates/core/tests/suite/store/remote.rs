//! The remote store (§5.1, §5.2): the lookup order, copying a hit into the
//! local store, who writes where, what a record whose blob is missing is,
//! and, in `invariants`, what holds over many seeds with faults.

use std::path::Path;

use crate::support::store::{
    self, LAPTOP, MAIN, PULL_REQUEST, a_blob_file, bucket_of, carry, key, keys, log_of, machine,
    open, settings, succeed,
};
use urepo_core::model::StoreSettings;
use urepo_core::store::{Objects, Remote, RemotePrefix, Sharing, StoreError, WorkspaceStore};
use urepo_core::{Error, ExitStatus, Fault};
use urepo_sys::sim::World;

/// The steps of run `run` of `world` that sent a request with `method`.
fn requests(world: &World, run: u32, method: &str) -> usize {
    world
        .trace()
        .steps()
        .iter()
        .filter(|step| step.run == run && step.text.starts_with(&format!("http {method} ")))
        .count()
}

#[test]
fn a_remote_hit_fills_the_local_store_and_the_next_lookup_is_local() {
    let mut main = machine(1, MAIN, Some("trusted"));
    main.run(async |sys| succeed(&open(sys), 1, "from main", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the main branch writes trusted");
    let mut laptop = machine(2, LAPTOP, None);
    carry(&mut main, &mut laptop);

    let found = laptop
        .run(async |sys| {
            let store = open(sys);
            let record = store.lookup(&key(1)).await.expect("the bucket answers");
            let record = record.expect("trusted holds the record");
            let restored = store
                .restore(&record, Path::new("/work/hub/api"))
                .await
                .expect("the record's outputs are local now");
            (log_of(&store, &record).await, restored.written)
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(found, ("from main".to_owned(), vec!["dist/app".to_owned()]));
    assert_eq!(
        laptop.files().read("/work/hub/api/dist/app"),
        Some(&b"built by from main"[..])
    );
    assert!(
        requests(&laptop, 1, "GET") > 0,
        "the first lookup asked the bucket"
    );

    let again = laptop
        .run(async |sys| open(sys).lookup(&key(1)).await.expect("it is local"))
        .finished()
        .expect("the run is not killed");
    assert!(again.is_some());
    assert_eq!(
        laptop
            .trace()
            .steps()
            .iter()
            .filter(|step| step.run == 2 && step.text.starts_with("http "))
            .count(),
        0,
        "the second lookup sent nothing"
    );
}

#[test]
fn a_lookup_reads_the_local_store_then_the_pull_request_then_trusted() {
    let mut trusted = machine(1, MAIN, Some("trusted"));
    trusted
        .run(async |sys| {
            let store = open(sys);
            succeed(&store, 1, "trusted one", Sharing::Shared)
                .await
                .unwrap();
            succeed(&store, 2, "trusted two", Sharing::Shared)
                .await
                .unwrap();
            succeed(&store, 4, "trusted four", Sharing::Shared)
                .await
                .unwrap();
        })
        .finished()
        .expect("the run is not killed");
    let mut pull_request = machine(2, PULL_REQUEST, Some("pr/1042"));
    carry(&mut trusted, &mut pull_request);
    pull_request
        .run(async |sys| {
            let store = open(sys);
            succeed(&store, 1, "pr one", Sharing::Shared).await.unwrap();
            succeed(&store, 3, "pr three", Sharing::Shared)
                .await
                .unwrap();
        })
        .finished()
        .expect("the run is not killed");

    // A second job of the same pull request, on a machine of its own, that
    // already has key 4 locally.
    let mut second = machine(3, PULL_REQUEST, Some("pr/1042"));
    carry(&mut pull_request, &mut second);
    let logs = second
        .run(async |sys| {
            let store = open(sys);
            succeed(&store, 4, "local four", Sharing::Private)
                .await
                .unwrap();
            let mut logs = Vec::new();
            for number in 1..=4 {
                let record = store.lookup(&key(number)).await.unwrap().unwrap();
                logs.push(log_of(&store, &record).await);
            }
            logs
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(logs, ["pr one", "trusted two", "pr three", "local four"]);

    // A machine that is in no pull request reads `trusted` only.
    let mut laptop = machine(4, LAPTOP, None);
    carry(&mut second, &mut laptop);
    let logs = laptop
        .run(async |sys| {
            let store = open(sys);
            let mut logs = Vec::new();
            for number in 1..=3 {
                let record = store.lookup(&key(number)).await.unwrap();
                match record {
                    Some(record) => logs.push(Some(log_of(&store, &record).await)),
                    None => logs.push(None),
                }
            }
            logs
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(
        logs,
        [
            Some("trusted one".to_owned()),
            Some("trusted two".to_owned()),
            None
        ]
    );
}

#[test]
fn a_laptop_sends_no_put() {
    let mut laptop = machine(1, LAPTOP, None);
    laptop
        .run(async |sys| succeed(&open(sys), 1, "built here", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("a local write needs no bucket");
    assert_eq!(requests(&laptop, 1, "PUT"), 0);
    assert!(
        laptop
            .trace()
            .steps()
            .iter()
            .all(|step| !step.text.starts_with("http PUT"))
    );
    assert!(bucket_of(&mut laptop).keys().next().is_none());
}

#[test]
fn a_result_that_may_not_be_shared_stays_local_even_in_ci() {
    let mut main = machine(1, MAIN, Some("trusted"));
    main.run(async |sys| succeed(&open(sys), 1, "secret task", Sharing::Private).await)
        .finished()
        .expect("the run is not killed")
        .expect("a local write needs no bucket");
    assert_eq!(requests(&main, 1, "PUT"), 0);
    assert!(
        Sharing::default() == Sharing::Private,
        "the safe choice is the default"
    );
}

#[test]
fn a_job_writes_to_the_prefix_it_names() {
    let mut pull_request = machine(1, PULL_REQUEST, Some("pr/1042"));
    pull_request
        .run(async |sys| succeed(&open(sys), 1, "shared", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("a pull request job writes its own prefix");
    let bucket = bucket_of(&mut pull_request);
    let names: Vec<String> = bucket.keys().map(str::to_owned).collect();
    assert_eq!(names.len(), 3, "a record and two blobs: {names:?}");
    assert!(
        names.iter().all(|name| name.starts_with("pr/1042/v1/")),
        "{names:?}"
    );
    store::assert_readable(bucket);
}

#[test]
fn a_pull_request_job_cannot_write_under_trusted_with_its_credentials() {
    let mut job = machine(1, PULL_REQUEST, Some("trusted"));
    let error = job
        .run(async |sys| succeed(&open(sys), 1, "sneaky", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("the bucket refuses the write");
    let StoreError::RemoteRefused { prefix, .. } = &error else {
        panic!("the error is a refusal, not {error}");
    };
    assert_eq!(prefix, "trusted");
    let message = error.to_string();
    assert!(
        message.contains("`trusted`") && message.contains("may not write there"),
        "{message}"
    );
    assert!(keys(bucket_of(&mut job), "trusted/").is_empty());

    // The local record is there for the next run, which has other credentials.
    let local = job
        .run(async |sys| open(sys).lookup(&key(1)).await.unwrap())
        .finished()
        .expect("the run is not killed");
    assert!(local.is_some(), "the task's result is not lost");
}

#[test]
fn a_write_without_credentials_is_refused_not_skipped() {
    let mut job = machine(1, MAIN, Some("trusted"));
    for name in [
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_SESSION_TOKEN",
    ] {
        job.set_variable(name, "");
    }
    let error = job
        .run(async |sys| succeed(&open(sys), 1, "anonymous", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("an unsigned write is refused");
    assert!(matches!(error, StoreError::NoCredentials { .. }), "{error}");
    assert!(
        error.to_string().contains("AWS_ACCESS_KEY_ID"),
        "the message names the variables: {error}"
    );
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
}

#[test]
fn a_record_whose_blob_is_missing_is_a_miss_in_the_bucket() {
    let mut main = machine(1, MAIN, Some("trusted"));
    main.run(async |sys| succeed(&open(sys), 1, "a log", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the main branch writes trusted");
    let blob = keys(bucket_of(&mut main), "trusted/v1/blobs/")
        .pop()
        .expect("the write left blobs");
    bucket_of(&mut main).remove_object(&blob);

    let mut laptop = machine(2, LAPTOP, None);
    carry(&mut main, &mut laptop);
    let (found, problems) = laptop
        .run(async |sys| {
            let store = open(sys);
            (
                store.lookup(&key(1)).await.unwrap(),
                store.remote_problems(),
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(found, None);
    assert!(
        problems.is_empty(),
        "a record without its blob is not an error: {problems:?}"
    );
}

#[test]
fn a_blob_of_the_bucket_that_does_not_hold_its_name_is_a_miss_with_a_problem() {
    let mut main = machine(1, MAIN, Some("trusted"));
    main.run(async |sys| succeed(&open(sys), 1, "a log", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the main branch writes trusted");
    for blob in keys(bucket_of(&mut main), "trusted/v1/blobs/") {
        bucket_of(&mut main).put_object(&blob, b"damaged", urepo_sys::Timestamp::default());
    }
    let mut laptop = machine(2, LAPTOP, None);
    carry(&mut main, &mut laptop);
    let (found, problems) = laptop
        .run(async |sys| {
            let store = open(sys);
            (
                store.lookup(&key(1)).await.unwrap(),
                store.remote_problems(),
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(found, None);
    assert_eq!(problems.len(), 1);
    assert!(
        problems[0].to_string().contains("no readable blob"),
        "{}",
        problems[0]
    );
}

#[test]
fn a_record_whose_blob_is_missing_is_a_miss_on_this_machine() {
    let mut laptop = World::new(1);
    laptop
        .run(async |sys| {
            let store = WorkspaceStore::open(sys, &StoreSettings::default(), "main").unwrap();
            succeed(&store, 1, "a log", Sharing::Private).await.unwrap();
        })
        .finished()
        .expect("the run is not killed");
    let blob = a_blob_file(&mut laptop);
    laptop.files_mut().remove(&blob);
    let found = laptop
        .run(async |sys| {
            WorkspaceStore::open(sys, &StoreSettings::default(), "main")
                .unwrap()
                .lookup(&key(1))
                .await
                .unwrap()
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(found, None);
}

#[test]
fn a_local_record_with_a_missing_blob_is_refilled_from_the_bucket() {
    let mut main = machine(1, MAIN, Some("trusted"));
    main.run(async |sys| succeed(&open(sys), 1, "a log", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the main branch writes trusted");
    let blob = a_blob_file(&mut main);
    main.files_mut().remove(&blob);
    main.run(async |sys| {
        let record = open(sys).lookup(&key(1)).await.unwrap();
        assert!(record.is_some(), "the bucket has the blob the disk lost");
    })
    .finished()
    .expect("the run is not killed");
    assert!(main.files().read(&blob).is_some());
}

#[test]
fn a_record_whose_blob_is_gone_is_replaced_by_the_next_writer() {
    let mut first = machine(1, MAIN, Some("trusted"));
    first
        .run(async |sys| succeed(&open(sys), 1, "first", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the main branch writes trusted");
    for blob in keys(bucket_of(&mut first), "trusted/v1/blobs/") {
        bucket_of(&mut first).remove_object(&blob);
    }
    let mut second = machine(2, MAIN, Some("trusted"));
    carry(&mut first, &mut second);
    second
        .run(async |sys| succeed(&open(sys), 1, "second", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the main branch writes trusted");
    store::assert_readable(bucket_of(&mut second));
    let mut third = machine(3, LAPTOP, None);
    carry(&mut second, &mut third);
    let log = third
        .run(async |sys| {
            let store = open(sys);
            let record = store
                .lookup(&key(1))
                .await
                .unwrap()
                .expect("the record is readable");
            log_of(&store, &record).await
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(log, "second");
}

#[test]
fn the_bucket_is_addressed_by_path_with_an_endpoint_and_by_host_without_one() {
    let mut with_endpoint = machine(1, LAPTOP, None);
    with_endpoint
        .run(async |sys| open(sys).lookup(&key(1)).await.unwrap())
        .finished()
        .expect("the run is not killed");
    let trace = with_endpoint.trace().to_string();
    assert!(
        trace.contains("http GET https://s3.test/bucket/trusted/v1/records/"),
        "{trace}"
    );

    let mut hosted = World::new(1);
    hosted.set_variable("AWS_REGION", "eu-west-1");
    hosted.set_variable("AWS_ACCESS_KEY_ID", LAPTOP);
    hosted.set_variable("AWS_SECRET_ACCESS_KEY", store::SECRET);
    hosted.serve(
        "https://bucket.s3.eu-west-1.amazonaws.com",
        urepo_sys::sim::Bucket::new("https://bucket.s3.eu-west-1.amazonaws.com")
            .allow_read(LAPTOP, ""),
    );
    let found = hosted
        .run(async |sys| open(sys).lookup(&key(1)).await.unwrap())
        .finished()
        .expect("the run is not killed");
    assert_eq!(found, None);
    let trace = hosted.trace().to_string();
    assert!(
        trace.contains("http GET https://bucket.s3.eu-west-1.amazonaws.com/trusted/v1/records/"),
        "{trace}"
    );
}

#[test]
fn a_folder_after_the_bucket_holds_both_prefixes() {
    let mut main = machine(1, MAIN, Some("trusted"));
    *bucket_of(&mut main) = urepo_sys::sim::Bucket::new(store::BASE)
        .allow_read(MAIN, "")
        .allow_write(MAIN, "ci/store/trusted/");
    main.run(async |sys| {
        let settings = StoreSettings {
            remote: Some("s3://bucket/ci/store/".to_owned()),
            ..StoreSettings::default()
        };
        let store = WorkspaceStore::open(sys, &settings, "main").unwrap();
        succeed(&store, 1, "nested", Sharing::Shared).await.unwrap();
    })
    .finished()
    .expect("the run is not killed");
    let bucket = bucket_of(&mut main);
    assert!(
        bucket
            .keys()
            .all(|name| name.starts_with("ci/store/trusted/v1/"))
    );
}

#[test]
fn a_listing_follows_the_continuation_and_names_objects_from_their_prefix() {
    let mut world = machine(1, MAIN, Some("trusted"));
    *bucket_of(&mut world) = urepo_sys::sim::Bucket::new(store::BASE)
        .allow_read(MAIN, "")
        .page_size(2);
    for number in 0..5 {
        bucket_of(&mut world).put_object(
            &format!("trusted/v1/blobs/aa/{number}"),
            vec![0; number],
            urepo_sys::Timestamp::default(),
        );
    }
    bucket_of(&mut world).put_object("pr/1/v1/blobs/aa/9", b"x", urepo_sys::Timestamp::default());
    let listed = world
        .run(async |sys| {
            let remote = Remote::from_variables(sys, "s3://bucket").unwrap();
            remote
                .objects(RemotePrefix::Trusted)
                .list("v1/blobs/")
                .await
                .unwrap()
        })
        .finished()
        .expect("the run is not killed");
    let names: Vec<(&str, u64)> = listed
        .iter()
        .map(|entry| (entry.name.as_str(), entry.size))
        .collect();
    assert_eq!(
        names,
        [
            ("v1/blobs/aa/0", 0),
            ("v1/blobs/aa/1", 1),
            ("v1/blobs/aa/2", 2),
            ("v1/blobs/aa/3", 3),
            ("v1/blobs/aa/4", 4),
        ]
    );
}

#[test]
fn the_remote_is_one_prefix_apart_from_the_other() {
    let mut pull_request = machine(1, PULL_REQUEST, Some("pr/1042"));
    pull_request
        .run(async |sys| succeed(&open(sys), 1, "mine", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("a pull request job writes its own prefix");
    let mut other = machine(2, PULL_REQUEST, Some("pr/2000"));
    carry(&mut pull_request, &mut other);
    let found = other
        .run(async |sys| open(sys).lookup(&key(1)).await.unwrap())
        .finished()
        .expect("the run is not killed");
    assert_eq!(found, None, "pr/2000 does not read pr/1042");
}

#[test]
fn a_pull_request_whose_event_cannot_be_read_is_refused() {
    let mut world = machine(1, PULL_REQUEST, Some("pr/1042"));
    world.set_variable("GITHUB_EVENT_PATH", "");
    let error = world
        .run(async |sys| WorkspaceStore::open(sys, &settings(), "main").err())
        .finished()
        .expect("the run is not killed")
        .expect("the event names no pull request");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert_eq!(
        error.to_string(),
        "the GitHub event of this pull request's run cannot be read: GITHUB_EVENT_PATH is not set"
    );
}

#[test]
fn a_run_of_a_workspace_without_a_remote_store_keeps_its_prefix_and_writes_nothing() {
    let mut world = machine(1, MAIN, Some("trusted"));
    world
        .run(async |sys| {
            let store = WorkspaceStore::open(sys, &StoreSettings::default(), "main").unwrap();
            succeed(&store, 1, "local", Sharing::Shared).await.unwrap();
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(bucket_of(&mut world).keys().count(), 0);
}

#[test]
fn a_pull_request_from_a_fork_reads_trusted_and_writes_nothing() {
    let mut main = machine(1, MAIN, Some("trusted"));
    main.run(async |sys| {
        succeed(&open(sys), 1, "main", Sharing::Shared)
            .await
            .unwrap()
    })
    .finished()
    .expect("the run is not killed");
    let mut fork = machine(2, PULL_REQUEST, None);
    store::from_fork(&mut fork);
    carry(&mut main, &mut fork);
    let found = fork
        .run(async |sys| {
            let store = open(sys);
            succeed(&store, 2, "fork", Sharing::Shared).await.unwrap();
            store.lookup(&key(1)).await.unwrap()
        })
        .finished()
        .expect("the run is not killed");
    assert!(found.is_some(), "a fork reads trusted");
    assert!(
        bucket_of(&mut fork)
            .keys()
            .all(|key| key.starts_with("trusted/")),
        "a fork writes nothing"
    );
}

#[test]
fn removing_a_record_removes_it_here_and_where_this_machine_writes() {
    let mut main = machine(1, MAIN, Some("trusted"));
    main.run(async |sys| {
        let store = open(sys);
        succeed(&store, 1, "doomed", Sharing::Shared).await.unwrap();
        succeed(&store, 2, "kept", Sharing::Shared).await.unwrap();
        store.remove(&key(1)).await.unwrap();
        assert!(store.lookup(&key(1)).await.unwrap().is_none());
        assert!(store.lookup(&key(2)).await.unwrap().is_some());
    })
    .finished()
    .expect("the run is not killed");
    let records = keys(bucket_of(&mut main), "trusted/v1/records/");
    assert_eq!(records.len(), 1, "{records:?}");
    assert!(records[0].contains(&key(2).hex()));
}

#[test]
fn a_canary_that_may_not_write_cannot_remove_from_the_bucket() {
    let mut main = machine(1, MAIN, Some("trusted"));
    main.run(async |sys| succeed(&open(sys), 1, "kept", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the main branch writes trusted");
    let mut job = machine(2, PULL_REQUEST, Some("trusted"));
    carry(&mut main, &mut job);
    let error = job
        .run(async |sys| open(sys).remove(&key(1)).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("the bucket refuses the delete");
    assert!(
        matches!(error, Error::Store(StoreError::RemoteRefused { .. })),
        "{error}"
    );
    assert_eq!(keys(bucket_of(&mut job), "trusted/v1/records/").len(), 1);
}
