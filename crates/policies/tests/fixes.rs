//! Enforces a rule of the design on the errors of the packages: an error
//! names the fix, on a line that starts with `fix:`.
//!
//! - Each message of an error type, in `#[error("...")]`, holds `fix:`, or
//!   only passes on the message of an error that it holds, such as `{0}` or
//!   `...: {source}`.
//! - Each error that the code makes from text, with `ExtensionError::new`,
//!   `Failure::usage`, `Failure::failed`, or a `message` of `TasksError` or
//!   `HistoryError`, holds `fix:` when the text is written in the code.
//!
//! Tests are left out.

use std::path::Path;

use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprCall, ExprStruct, File, Ident, Item, Lit, LitStr, Member};
use urepo_policies::{Metadata, Tree};

/// The source folders of the packages that a person meets through urepo.
const SOURCES: [&str; 4] = [
    "crates/api/src",
    "crates/core/src",
    "crates/cli/src",
    "crates/ext",
];

/// The calls that make an error from text, by the last two names of their
/// path.
const MAKERS: [[&str; 2]; 3] = [
    ["ExtensionError", "new"],
    ["Failure", "usage"],
    ["Failure", "failed"],
];

/// The error types whose `message` field is the whole message.
const MESSAGES: [&str; 2] = ["TasksError", "HistoryError"];

/// The placeholders that pass on the message of an error that an error
/// holds, which names its own fix.
const CAUSES: [&str; 3] = ["{0}", "{source}", "{message}"];

/// The messages that the design shows with no `fix:` line: a word that is a
/// project and a task asks which one, and shows both commands in place of a
/// fix.
const SHOWN: [&str; 1] = ["{word} is a project and a task. Which one?"];

/// Whether `message`, the text of an error, names its fix or only passes on
/// the message of an error that it holds.
fn names_fix(message: &str) -> bool {
    message.contains("fix:")
        || CAUSES.contains(&message)
        || message
            .rsplit_once(": ")
            .is_some_and(|(_, last)| CAUSES.contains(&last))
        || SHOWN.iter().any(|shown| message.starts_with(shown))
}

/// The messages of a file that name no fix, each with what makes it.
#[derive(Default)]
struct Messages {
    missing: Vec<String>,
}

impl Messages {
    fn check(&mut self, what: &str, message: &str) {
        if !names_fix(message) {
            self.missing.push(format!("{what}: {message:?}"));
        }
    }
}

fn is_test(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        attribute.path().is_ident("cfg")
            && attribute
                .parse_args::<Ident>()
                .is_ok_and(|argument| argument == "test")
    })
}

/// The text of `expression` when the code writes it: a string, a string with
/// `to_owned`, `to_string`, or `into`, or the first argument of `format!`.
fn written(expression: &Expr) -> Option<String> {
    match expression {
        Expr::Lit(literal) => match &literal.lit {
            Lit::Str(text) => Some(text.value()),
            _ => None,
        },
        Expr::MethodCall(call) => written(&call.receiver),
        Expr::Macro(call) if call.mac.path.is_ident("format") => {
            let tokens = call.mac.tokens.clone().into_iter().next()?;
            syn::parse2::<LitStr>(tokens.into())
                .ok()
                .map(|text| text.value())
        }
        Expr::Reference(reference) => written(&reference.expr),
        _ => None,
    }
}

impl Visit<'_> for Messages {
    fn visit_item(&mut self, item: &Item) {
        let attributes = match item {
            Item::Mod(module) => &module.attrs,
            Item::Fn(function) => &function.attrs,
            Item::Impl(block) => &block.attrs,
            _ => return visit::visit_item(self, item),
        };
        if !is_test(attributes) {
            visit::visit_item(self, item);
        }
    }

    fn visit_attribute(&mut self, attribute: &Attribute) {
        if attribute.path().is_ident("error")
            && let Ok(text) = attribute.parse_args::<LitStr>()
        {
            self.check("#[error]", &text.value());
        }
    }

    fn visit_expr_call(&mut self, call: &ExprCall) {
        if let Expr::Path(path) = call.func.as_ref() {
            let names: Vec<String> = path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            let last = names.len().checked_sub(2).map(|start| &names[start..]);
            if let Some(last) = last
                && MAKERS.iter().any(|maker| maker == last)
                && let Some(text) = call.args.first().and_then(written)
            {
                self.check(&last.join("::"), &text);
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_struct(&mut self, structure: &ExprStruct) {
        let named = structure
            .path
            .segments
            .last()
            .is_some_and(|segment| MESSAGES.iter().any(|name| segment.ident == name));
        if named {
            for field in &structure.fields {
                if let Member::Named(name) = &field.member
                    && name == "message"
                    && let Some(text) = written(&field.expr)
                {
                    self.check("message", &text);
                }
            }
        }
        visit::visit_expr_struct(self, structure);
    }
}

/// The messages of `text`, Rust source, that name no fix.
fn missing(text: &str) -> Vec<String> {
    let file: File = syn::parse_file(text).expect("a Rust file of the workspace parses");
    let mut messages = Messages::default();
    messages.visit_file(&file);
    messages.missing
}

#[test]
fn every_error_of_the_new_packages_names_its_fix() {
    let root = Metadata::read().workspace_root;
    let mut found = Vec::new();
    for folder in SOURCES {
        for path in Tree::files(&root.join(folder), "rs", &["tests"]) {
            if path.file_name().is_some_and(|name| name == "tests.rs") {
                continue;
            }
            let relative = path.strip_prefix(&root).unwrap_or(&path);
            for message in missing(&Tree::read(&path)) {
                found.push(format!("{}: {message}", Path::new(relative).display()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "errors that name no fix; add a line \"\\n  fix: ...\":\n  {}",
        found.join("\n  ")
    );
}

#[test]
fn an_error_without_a_fix_is_found_and_one_that_passes_a_cause_on_is_not() {
    let text = r#"
        #[derive(Error)]
        enum E {
            #[error("a is gone")]
            Gone,
            #[error("b is gone\n  fix: urepo list")]
            Fixed,
            #[error("{0}")]
            Forward(X),
            #[error("cannot read it: {reason}")]
            Reason { reason: String },
            #[error("the build of {project} failed: {source}")]
            Cause { project: String, source: X },
        }
        fn f() {
            let _ = ExtensionError::new(format!("{x} broke"));
            let _ = Failure::usage("y broke\n  fix: urepo help");
            let _ = TasksError { message: "z broke".to_owned() };
            let _ = ExtensionError::new(message);
        }
        #[cfg(test)]
        mod tests { fn g() { let _ = ExtensionError::new("in a test"); } }
    "#;
    assert_eq!(
        missing(text),
        [
            "#[error]: \"a is gone\"",
            "#[error]: \"cannot read it: {reason}\"",
            "ExtensionError::new: \"{x} broke\"",
            "message: \"z broke\"",
        ]
    );
}
