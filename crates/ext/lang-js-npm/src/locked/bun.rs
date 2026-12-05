//! The locked packages of a member in a `bun.lock` of version 1.

use serde_json::{Map, Value};

use crate::locked::walk::{self, Step};

/// A `bun.lock` of version 1.
#[derive(Debug)]
pub(crate) struct BunLock {
    workspaces: Map<String, Value>,
    packages: Map<String, Value>,
}

/// An entry of the lockfile.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Entry {
    /// A member, by its folder from the lockfile, with `""` for the root.
    Workspace(String),
    /// A package, by its key in `packages`, such as `a/react` for the
    /// `react` that only `a` uses.
    Package(String),
}

/// The kinds of dependency that must be in the lockfile.
const REQUIRED: [&str; 2] = ["dependencies", "devDependencies"];

/// The kinds of dependency that can be missing from the lockfile.
const OPTIONAL: [&str; 2] = ["optionalDependencies", "peerDependencies"];

impl BunLock {
    /// The lockfile in `text`, or `None` when it is not of version 1.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(&plain_json(text)).ok()?;
        (value.get("lockfileVersion")?.as_u64()? == 1).then_some(())?;
        Some(Self {
            workspaces: value.get("workspaces")?.as_object()?.clone(),
            packages: value.get("packages")?.as_object()?.clone(),
        })
    }

    /// What stands for the packages that the member in `member`, from the
    /// folder of the lockfile, and the root of the workspace reach.
    pub(crate) fn fingerprint(&self, member: &str) -> Option<String> {
        let member = if member == "." { "" } else { member };
        let starts = vec![
            Entry::Workspace(member.to_owned()),
            Entry::Workspace(String::new()),
        ];
        let packages = walk::walk(starts, |entry| self.step(entry))?;
        Some(walk::fingerprint("", &packages))
    }

    fn step(&self, entry: &Entry) -> Option<Step<Entry>> {
        match entry {
            Entry::Workspace(path) => {
                let workspace = self.workspaces.get(path)?;
                let scope: Vec<String> = workspace
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|name| vec![name.to_owned()])
                    .unwrap_or_default();
                let next = self.next(&scope, workspace, &REQUIRED)?;
                Some(Step {
                    package: None,
                    next,
                })
            }
            Entry::Package(key) => {
                let tuple = self.packages.get(key)?.as_array()?;
                let ident = tuple.first()?.as_str()?;
                if let Some((_, path)) = ident.split_once("@workspace:") {
                    return Some(Step {
                        package: None,
                        next: vec![Entry::Workspace(path.to_owned())],
                    });
                }
                let empty = Value::Object(Map::new());
                let info = tuple.iter().find(|item| item.is_object()).unwrap_or(&empty);
                let next = self.next(&names(key), info, &["dependencies"])?;
                Some(Step {
                    package: Some(Value::Array(tuple.clone()).to_string()),
                    next,
                })
            }
        }
    }

    /// The packages that the dependencies of `of` name, from the package
    /// whose path of names is `scope`. A missing one of `required` kinds
    /// means that it cannot tell.
    fn next(&self, scope: &[String], of: &Value, required: &[&str]) -> Option<Vec<Entry>> {
        let mut next = Vec::new();
        let dependencies = |kind: &str| {
            of.get(kind)
                .and_then(Value::as_object)
                .map(|map| map.keys().cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        };
        for kind in required {
            for name in dependencies(kind) {
                next.push(Entry::Package(self.resolve(scope, &name)?));
            }
        }
        for kind in OPTIONAL {
            next.extend(
                dependencies(kind)
                    .iter()
                    .filter_map(|name| self.resolve(scope, name))
                    .map(Entry::Package),
            );
        }
        Some(next)
    }

    /// The key that `name` means from the package whose path of names is
    /// `scope`: the longest `<scope>/<name>` that is there, as Bun hoists.
    fn resolve(&self, scope: &[String], name: &str) -> Option<String> {
        (0..=scope.len()).rev().find_map(|depth| {
            let mut key = scope[..depth].join("/");
            if !key.is_empty() {
                key.push('/');
            }
            key.push_str(name);
            self.packages.contains_key(&key).then_some(key)
        })
    }
}

/// The names of the packages on the path of `key`, where a scope such as
/// `@acme` joins the name after it: `@acme/ui/react` is `@acme/ui`, `react`.
fn names(key: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut scope: Option<&str> = None;
    for part in key.split('/') {
        match scope.take() {
            Some(scope) => names.push(format!("{scope}/{part}")),
            None if part.starts_with('@') => scope = Some(part),
            None => names.push(part.to_owned()),
        }
    }
    names
}

/// `text` without the comments and the commas before a `}` or a `]` that
/// JSONC allows and JSON does not.
fn plain_json(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    let mut in_string = false;
    while let Some(character) = characters.next() {
        if in_string {
            plain.push(character);
            match character {
                '\\' => plain.extend(characters.next()),
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match character {
            '"' => {
                in_string = true;
                plain.push(character);
            }
            '/' if characters.peek() == Some(&'/') => {
                for skipped in characters.by_ref() {
                    if skipped == '\n' {
                        plain.push('\n');
                        break;
                    }
                }
            }
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                let mut last = ' ';
                for skipped in characters.by_ref() {
                    if last == '*' && skipped == '/' {
                        break;
                    }
                    last = skipped;
                }
            }
            '}' | ']' => {
                let kept = plain.trim_end().len();
                if plain[..kept].ends_with(',') {
                    plain.truncate(kept - 1);
                }
                plain.push(character);
            }
            _ => plain.push(character),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"{
  "lockfileVersion": 1,
  "workspaces": {
    "": {
      "name": "acme",
      "devDependencies": {
        "vitest": "^3.0.0",
      },
    },
    "apps/web": {
      "name": "@acme/web",
      "dependencies": {
        "@acme/ui": "workspace:*",
        "react": "^19.0.0",
      },
    },
    "libs/ui": {
      "name": "@acme/ui",
      "dependencies": {
        "clsx": "^2.0.0",
      },
    },
  },
  "packages": {
    "@acme/ui": ["@acme/ui@workspace:libs/ui"],
    "@acme/web": ["@acme/web@workspace:apps/web"],
    "clsx": ["clsx@2.1.0", "", {}, "sha512-clsx"],
    "react": ["react@19.0.0", "", {}, "sha512-react"],
    "@acme/ui/clsx": ["clsx@1.0.0", "", {}, "sha512-old"],
    "vitest": ["vitest@3.0.0", "", { "optionalDependencies": { "fsevents": "2.3.3" } }, "sha512-vitest"],
  }
}
"#;

    fn with(from: &str, to: &str) -> BunLock {
        BunLock::parse(&LOCK.replace(from, to)).unwrap()
    }

    #[test]
    fn a_member_takes_its_own_hoisted_version_first() {
        let before = BunLock::parse(LOCK).unwrap();
        let top = with("sha512-clsx", "sha512-clsx2");
        assert_eq!(before.fingerprint("libs/ui"), top.fingerprint("libs/ui"));
        let own = with("sha512-old", "sha512-old2");
        assert_ne!(before.fingerprint("libs/ui"), own.fingerprint("libs/ui"));
        assert_ne!(before.fingerprint("apps/web"), own.fingerprint("apps/web"));
    }

    #[test]
    fn a_bump_changes_only_the_members_that_reach_the_package() {
        let before = BunLock::parse(LOCK).unwrap();
        let after = with("sha512-react", "sha512-react2");
        assert_ne!(
            before.fingerprint("apps/web"),
            after.fingerprint("apps/web")
        );
        assert_eq!(before.fingerprint("libs/ui"), after.fingerprint("libs/ui"));
        let root = with("sha512-vitest", "sha512-vitest2");
        assert_ne!(before.fingerprint("libs/ui"), root.fingerprint("libs/ui"));
    }

    #[test]
    fn it_cannot_tell_for_another_version_a_missing_member_or_a_missing_package() {
        assert!(
            BunLock::parse(&LOCK.replace("\"lockfileVersion\": 1", "\"lockfileVersion\": 0"))
                .is_none()
        );
        let lock = BunLock::parse(LOCK).unwrap();
        assert_eq!(lock.fingerprint("apps/gone"), None);
        let broken = with("\"react\": [", "\"reactx\": [");
        assert_eq!(broken.fingerprint("apps/web"), None);
    }

    #[test]
    fn a_scope_joins_the_name_after_it() {
        assert_eq!(names("@acme/ui/react"), ["@acme/ui", "react"]);
        assert_eq!(names("a/b"), ["a", "b"]);
    }

    #[test]
    fn jsonc_loses_its_comments_and_its_last_commas() {
        let plain = plain_json("{\"a\": [1, 2,], // one\n \"b\": \"x,]\", /* two */ }");
        let value: Value = serde_json::from_str(&plain).unwrap();
        assert_eq!(value["a"][1], 2);
        assert_eq!(value["b"], "x,]");
    }
}
