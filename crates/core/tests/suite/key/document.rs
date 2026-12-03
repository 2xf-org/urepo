//! The key document: its canonical JSON, and a key
//! that every field changes.

use std::collections::{BTreeMap, BTreeSet};

use urepo_core::key::{After, Key, KeyDocument, KeyPlatform, ToolPin};
use urepo_core::model::{Checksum, ExtensionName, Hash, PlatformScope, Supplier};
use urepo_sys::{Architecture, OperatingSystem, Platform};

const LINUX: Platform = Platform {
    operating_system: OperatingSystem::Linux,
    architecture: Architecture::X86_64,
};

const MACOS: Platform = Platform {
    operating_system: OperatingSystem::Macos,
    architecture: Architecture::Aarch64,
};

/// A full hash whose digits start as the listing's elided ones do.
fn hash(start: &str) -> Hash {
    format!("b3:{start:0<64}")
        .parse()
        .expect("the test writes a valid value")
}

fn pin(version: &str, start: &str) -> ToolPin {
    ToolPin::Host {
        version: version.parse().expect("the test writes a valid value"),
        hash: format!("sha256:{start:0<64}")
            .parse::<Checksum>()
            .expect("the test writes a valid value"),
    }
}

/// A key document with every field filled in.
fn full_document() -> KeyDocument {
    KeyDocument {
        v: KeyDocument::VERSION,
        task: "hub/api:test"
            .parse()
            .expect("the test writes a valid value"),
        ext: Supplier::Explicit,
        run: vec!["node tools/testing/python.mjs hub-api".to_owned()],
        env: BTreeMap::from([(
            "HUB_ENVIRONMENT"
                .parse()
                .expect("the test writes a valid value"),
            "test".to_owned(),
        )]),
        pass: BTreeMap::from([(
            "CI".parse().expect("the test writes a valid value"),
            Some("true".to_owned()),
        )]),
        secrets: BTreeSet::new(),
        tools: BTreeMap::from([
            (
                "python".parse().expect("the test writes a valid value"),
                pin("3.13.2", "41c0"),
            ),
            (
                "node".parse().expect("the test writes a valid value"),
                pin("24.18.0", "9e2f"),
            ),
        ]),
        platform: KeyPlatform::Host(LINUX),
        inputs: hash("7d19"),
        after: BTreeMap::from([(
            "core:pyext".parse().expect("the test writes a valid value"),
            After::Outputs(hash("88a1")),
        )]),
        images: BTreeMap::from([(
            "hub-backend-test"
                .parse()
                .expect("the test writes a valid value"),
            Key::from_hash(hash("c44e")),
        )]),
    }
}

#[test]
fn a_full_document_is_canonical_json_byte_for_byte() {
    let zeros = |start: &str| format!("{start:0<64}");
    let expected = format!(
        concat!(
            r#"{{"after":{{"core:pyext":"out:b3:{}"}},"env":{{"HUB_ENVIRONMENT":"test"}},"#,
            r#""ext":{{"id":"explicit","schema":1}},"images":{{"hub-backend-test":"key:b3:{}"}},"#,
            r#""inputs":"b3:{}","pass":{{"CI":"true"}},"platform":"linux-x86_64","#,
            r#""run":["node tools/testing/python.mjs hub-api"],"secrets":[],"task":"hub/api:test","#,
            r#""tools":{{"node":"24.18.0+sha256:{}","python":"3.13.2+sha256:{}"}},"v":1}}"#,
        ),
        zeros("88a1"),
        zeros("c44e"),
        zeros("7d19"),
        zeros("9e2f"),
        zeros("41c0"),
    );
    assert_eq!(full_document().to_canonical_json(), expected);
}

#[test]
fn the_key_is_the_blake3_hash_of_the_canonical_json() {
    let document = full_document();
    let key = document.key();
    assert_eq!(
        key.hash(),
        Hash::of(document.to_canonical_json().as_bytes())
    );
    assert_eq!(key.to_string(), format!("b3:{}", key.hex()));
    assert_eq!(key.to_string().parse::<Key>().unwrap(), key);
}

#[test]
fn a_platform_of_any_is_one_key_on_every_platform_class() {
    let on = |host| {
        let mut document = full_document();
        document.platform = KeyPlatform::of(PlatformScope::Any, host);
        document.key()
    };
    assert_eq!(on(LINUX), on(MACOS));
    assert_eq!(
        KeyPlatform::of(PlatformScope::Any, LINUX).to_string(),
        "any"
    );
}

#[test]
fn a_platform_of_host_is_one_key_per_platform() {
    let on = |host| {
        let mut document = full_document();
        document.platform = KeyPlatform::of(PlatformScope::Host, host);
        document.key()
    };
    assert_ne!(on(LINUX), on(MACOS));
}

#[test]
fn the_order_of_secrets_does_not_change_the_key() {
    let with = |names: [&str; 2]| {
        let mut document = full_document();
        document.secrets = names.iter().map(|name| name.parse().unwrap()).collect();
        document.key()
    };
    assert_eq!(with(["TOKEN", "AWS_KEY"]), with(["AWS_KEY", "TOKEN"]));
}

#[test]
fn ext_schema_changes_the_key() {
    let at = |schema| {
        let mut document = full_document();
        document.ext = Supplier::Extension {
            name: "uv".parse::<ExtensionName>().unwrap(),
            schema,
        };
        document.key()
    };
    assert_ne!(at(1), at(2));
}

/// One test per field of the key document, and `v`: changing the field changes the
/// key.
macro_rules! each_field_changes_the_key {
    ($($test:ident: |$document:ident| $change:expr;)+) => {$(
        #[test]
        fn $test() {
            let original = full_document();
            let mut $document = full_document();
            $change;
            assert_ne!($document, original, "the change must change the document");
            assert_ne!($document.key(), original.key());
        }
    )+};
}

each_field_changes_the_key! {
    v_changes_the_key: |document| document.v = 2;
    task_changes_the_key: |document| document.task = "hub/api:lint".parse().unwrap();
    ext_id_changes_the_key: |document| document.ext = Supplier::Extension {
        name: "uv".parse::<ExtensionName>().unwrap(),
        schema: 1,
    };
    run_changes_the_key: |document| document.run.push("echo done".to_owned());
    env_changes_the_key: |document| document.env.insert(
        "HUB_ENVIRONMENT".parse().unwrap(),
        "prod".to_owned(),
    );
    pass_changes_the_key: |document| document.pass.insert("CI".parse().unwrap(), None);
    secrets_changes_the_key: |document| document.secrets.insert("TOKEN".parse().unwrap());
    tools_changes_the_key: |document| document.tools.insert(
        "python".parse().unwrap(),
        pin("3.13.3", "41c0"),
    );
    tool_archive_changes_the_key: |document| document.tools.insert(
        "python".parse().unwrap(),
        pin("3.13.2", "41c1"),
    );
    platform_changes_the_key: |document| document.platform = KeyPlatform::Host(MACOS);
    inputs_changes_the_key: |document| document.inputs = hash("7d1a");
    after_changes_the_key: |document| document.after.insert(
        "core:pyext".parse().unwrap(),
        After::Key(Key::from_hash(hash("88a1"))),
    );
    images_changes_the_key: |document| document.images.insert(
        "hub-backend-test".parse().unwrap(),
        Key::from_hash(hash("c44f")),
    );
}
