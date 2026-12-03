//! Golden files: a contract written down as plain text beside its tests,
//! compared byte for byte. `UREPO_BLESS=1` writes every golden a test
//! compares instead of comparing it.

use std::path::Path;
use std::{env, fs};

/// Compares `actual` with `tests/suite/contracts/golden/<name>` of this crate,
/// or writes it there when `UREPO_BLESS=1`.
///
/// # Panics
///
/// When they differ, with the first line that differs and the command that
/// regenerates the golden.
pub(crate) fn assert_golden(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/suite/contracts/golden")
        .join(name);
    if env::var("UREPO_BLESS").as_deref() == Ok("1") {
        fs::write(&path, actual).expect("the golden can be written");
        return;
    }
    let bless = "UREPO_BLESS=1 cargo test -p urepo-import --test suite contracts::";
    let expected = fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "the golden {} does not exist; write it with `{bless}`",
            path.display()
        )
    });
    if expected == actual {
        return;
    }
    let first = expected
        .lines()
        .zip(actual.lines())
        .position(|(old, new)| old != new)
        .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
    panic!(
        "the golden {} differs from what the code produces now, first at line {}:\n- {}\n+ {}\n\
         If the change is deliberate, regenerate it with `{bless}`.",
        path.display(),
        first + 1,
        expected.lines().nth(first).unwrap_or("(end of text)"),
        actual.lines().nth(first).unwrap_or("(end of text)"),
    );
}
