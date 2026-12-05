//! The rules of the file that look at the values of its keys: names that
//! can be typed back, exact versions, tasks that wait for each other, a
//! deploy with no environment, and the names of languages, deploy
//! extensions, and tools.

use std::collections::{BTreeMap, BTreeSet};

use urepo_api::{Config, DeployConfig, Extensions, TaskConfig, Tool, is_name, is_project_name};

use crate::config::problem::Problem;
use crate::words;

/// The names that the file can use: those of the extensions that ship, and
/// of the tools that urepo knows where to get.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// The languages, as `lang` writes them, such as `rust`.
    pub languages: Vec<String>,
    /// The deploy extensions, as `deploy` writes them.
    pub deploys: Vec<String>,
    /// The tools, as `[tools]` writes them.
    pub tools: Vec<String>,
}

impl Known {
    /// The names of `extensions`, with `tools`.
    #[must_use]
    pub fn new(extensions: &Extensions, tools: &[&str]) -> Self {
        Self {
            languages: extensions
                .languages
                .iter()
                .map(|language| language.name().to_owned())
                .collect(),
            deploys: extensions
                .deploys
                .iter()
                .map(|deploy| deploy.name().to_owned())
                .collect(),
            tools: tools.iter().map(|&tool| tool.to_owned()).collect(),
        }
    }
}

/// The problems of `config` that look at more than one key, and, with
/// `known`, its names.
pub(crate) fn problems(config: &Config, known: Option<&Known>) -> Vec<Problem> {
    let mut problems = values(config);
    problems.extend(deploys_after(config));
    for (project, written) in &config.projects {
        problems.extend(waits(config, project, &written.tasks));
        if written.deploy.is_some() && config.environments.is_empty() {
            let key = format!("project.{project}.deploy");
            problems.push(Problem {
                line: config.line(&key),
                message: format!("{key} needs environments"),
                fix: "add environments = [\"dev\"] at the top".to_owned(),
            });
        }
    }
    if let Some(known) = known {
        problems.extend(names(config, known));
    }
    problems
}

/// Whether `name` can name an environment: letters, digits, `_`, and `-`.
fn is_environment_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|character| character.is_alphanumeric() || "_-".contains(character))
}

/// Whether `name` can name a variable of the shell.
fn is_variable(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Whether `version` is an exact version, such as `24.18.0` or
/// `1.0.0-rc.1`: two or more numbers with `.` between them, and a part after
/// `-`, such as `rc.1`.
fn is_exact(version: &str) -> bool {
    let (numbers, pre) = version.split_once('-').unwrap_or((version, "x"));
    let parts: Vec<&str> = numbers.split('.').collect();
    parts.len() >= 2
        && parts.iter().all(|part| {
            !part.is_empty() && part.chars().all(|character| character.is_ascii_digit())
        })
        && !pre.is_empty()
        && pre
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '.')
}

/// The problems of single values: the name, the version of urepo,
/// environments, versions of tools, the bucket, and names of variables.
fn values(config: &Config) -> Vec<Problem> {
    let mut problems = Vec::new();
    if config.line("name").is_some() && !is_project_name(&config.name) {
        problems.push(Problem {
            line: config.line("name"),
            message: format!(
                "name is {:?}, which is not a name that you can type",
                config.name
            ),
            fix: "write name = \"<the name of the repository>\" with letters, digits, ., _, and -"
                .to_owned(),
        });
    }
    if config.line("urepo").is_some() && !is_exact(&config.urepo) {
        problems.push(Problem {
            line: config.line("urepo"),
            message: format!("urepo is {:?}, which is not an exact version", config.urepo),
            fix: format!(
                "write the exact version of urepo, such as urepo = \"{}\"",
                env!("CARGO_PKG_VERSION")
            ),
        });
    }
    for environment in &config.environments {
        if !is_environment_name(&environment.name) {
            problems.push(Problem {
                line: config.line("environments"),
                message: format!(
                    "environments names {:?}, which is not a name that you can type",
                    environment.name
                ),
                fix: "write each environment with letters, digits, _, and -, starting with a letter or a digit".to_owned(),
            });
        }
    }
    let pins = config
        .tools
        .iter()
        .map(|tool| ("tools".to_owned(), tool))
        .chain(config.projects.iter().flat_map(|(name, written)| {
            written
                .tools
                .iter()
                .map(move |tool| (format!("project.{name}.tools"), tool))
        }));
    for (table, tool) in pins {
        if !is_exact(&tool.version) {
            let key = format!("{table}.{}", tool.name);
            problems.push(Problem {
                line: config.line(&key),
                message: format!("{key} is {:?}, which is not an exact version", tool.version),
                fix: format!(
                    "write the exact version of {}, such as {} = \"1.2.3\"",
                    tool.name, tool.name
                ),
            });
        }
    }
    if let Some(cache) = &config.cache
        && !cache.bucket.starts_with("s3://")
    {
        problems.push(Problem {
            line: config.line("cache.bucket"),
            message: format!(
                "cache.bucket is {:?}, which is not an s3:// address",
                cache.bucket
            ),
            fix: "write bucket = \"s3://<the name of the bucket>\"".to_owned(),
        });
    }
    problems.extend(variables(config));
    problems.extend(names_of_tables(config));
    problems
}

/// The problems of the names that the file gives to tasks, tools,
/// languages, and deploy extensions, and of the names that `lang` and
/// `deploy` write.
fn names_of_tables(config: &Config) -> Vec<Problem> {
    let mut keys: Vec<(String, &str)> = Vec::new();
    for tool in &config.tools {
        keys.push((format!("tools.{}", tool.name), &tool.name));
    }
    for name in config.sources.keys() {
        keys.push((format!("tool.{name}"), name));
    }
    for name in config.deploys.keys() {
        keys.push((format!("deploy.{name}"), name));
    }
    for (name, language) in &config.languages {
        keys.push((format!("lang.{name}"), name));
        for task in language.tasks.keys() {
            keys.push((format!("lang.{name}.task.{task}"), task));
        }
    }
    for (name, written) in &config.projects {
        for task in written.tasks.keys() {
            keys.push((format!("project.{name}.task.{task}"), task));
        }
        for tool in &written.tools {
            keys.push((format!("project.{name}.tools.{}", tool.name), &tool.name));
        }
        if let Some(lang) = &written.lang {
            keys.push((format!("project.{name}.lang"), lang));
        }
        if let Some(extension) = written
            .deploy
            .as_ref()
            .and_then(|deploy| deploy.extension.as_deref())
        {
            keys.push((format!("project.{name}.deploy"), extension));
        }
    }
    keys.into_iter()
        .filter(|(_, name)| !is_name(name))
        .map(|(key, name)| Problem {
            line: config
                .line(&key)
                .or_else(|| config.line(&format!("{key}.use"))),
            message: format!("{key} names {name:?}, which is not a name that you can type"),
            fix: format!(
                "write {key} with letters, digits, ., _, and -, starting with a letter or a digit"
            ),
        })
        .collect()
}

/// The problems of names of variables that no shell can have.
fn variables(config: &Config) -> Vec<Problem> {
    let mut named: Vec<(String, &str)> = config
        .passthrough
        .iter()
        .map(|name| ("passthrough".to_owned(), name.as_str()))
        .collect();
    named.extend(
        config
            .env
            .keys()
            .map(|name| (format!("env.{name}"), name.as_str())),
    );
    let tasks = config
        .projects
        .iter()
        .flat_map(|(name, written)| {
            written
                .tasks
                .iter()
                .map(move |(task, written)| (format!("project.{name}.task.{task}"), written))
        })
        .chain(config.languages.iter().flat_map(|(name, written)| {
            written
                .tasks
                .iter()
                .map(move |(task, written)| (format!("lang.{name}.task.{task}"), written))
        }));
    for (path, task) in tasks {
        for (key, names) in [("env", &task.env), ("secrets", &task.secrets)] {
            for name in names.iter().flatten() {
                named.push((format!("{path}.{key}"), name.as_str()));
            }
        }
    }
    named
        .into_iter()
        .filter(|(_, name)| !is_variable(name))
        .map(|(key, name)| {
            let message = if key.ends_with(name) && key.starts_with("env.") {
                format!("{key} is not the name of a variable")
            } else {
                format!("{key} names {name:?}, which is not the name of a variable")
            };
            Problem {
                line: config.line(&key),
                message,
                fix: "write a name of letters, digits, and _ that does not start with a digit"
                    .to_owned(),
            }
        })
        .collect()
}

/// The names that `config` writes and that are not in `known` or in the
/// file.
fn names(config: &Config, known: &Known) -> Vec<Problem> {
    let mut problems = Vec::new();
    problems.extend(tools(config, known, "tools", &config.tools));
    for (name, written) in &config.projects {
        if let Some(lang) = &written.lang
            && !is_language(config, known, lang)
        {
            let key = format!("project.{name}.lang");
            problems.push(Problem {
                line: config.line(&key),
                message: format!("{key} names {lang}, which is not a language"),
                fix: format!(
                    "write {}, add a [lang.{lang}] table, or pin urepo-lang-{lang} in [tools]",
                    either(&known.languages)
                ),
            });
        }
        if let Some(problem) = deploy(config, known, name, written.deploy.as_ref()) {
            problems.push(problem);
        }
        problems.extend(tools(
            config,
            known,
            &format!("project.{name}.tools"),
            &written.tools,
        ));
    }
    problems
}

/// Whether `lang` names a language: one that ships, one of `[lang.<name>]`,
/// or a program of `[tools]`, whose language is the first word after
/// `urepo-lang-`, so `urepo-lang-go-mod` gives `go`.
fn is_language(config: &Config, known: &Known, lang: &str) -> bool {
    known.languages.iter().any(|known| known == lang)
        || config.languages.contains_key(lang)
        || config.tools.iter().any(|tool| {
            tool.name
                .strip_prefix("urepo-lang-")
                .and_then(|rest| rest.split('-').next())
                == Some(lang)
        })
}

/// The problem of the deploy of the project `name`, when it names a deploy
/// extension that is not one.
fn deploy(
    config: &Config,
    known: &Known,
    name: &str,
    deploy: Option<&DeployConfig>,
) -> Option<Problem> {
    let extension = deploy?.extension.as_deref()?;
    let is_deploy = known.deploys.iter().any(|known| known == extension)
        || config.deploys.contains_key(extension)
        || pins(config, &format!("urepo-deploy-{extension}"));
    if is_deploy {
        return None;
    }
    let short = format!("project.{name}.deploy");
    let long = format!("{short}.use");
    let key = if config.line(&long).is_some() {
        long
    } else {
        short
    };
    Some(Problem {
        line: config.line(&key),
        message: format!("{key} names {extension}, which is not a deploy extension"),
        fix: format!(
            "write {}, add a [deploy.{extension}] table, or pin urepo-deploy-{extension} in [tools]",
            either(&known.deploys)
        ),
    })
}

/// The problems of the pins of `table`, such as `tools`, that name no tool.
fn tools(config: &Config, known: &Known, table: &str, pinned: &[Tool]) -> Vec<Problem> {
    let names: Vec<&str> = known.tools.iter().map(String::as_str).collect();
    pinned
        .iter()
        .filter(|tool| {
            !names.contains(&tool.name.as_str())
                && !config.sources.contains_key(&tool.name)
                && !tool.name.starts_with("urepo-lang-")
                && !tool.name.starts_with("urepo-deploy-")
        })
        .map(|tool| {
            let key = format!("{table}.{}", tool.name);
            let add = format!("add a [tool.{}] table", tool.name);
            let close = words::nearest_close(&tool.name, &names);
            Problem {
                line: config.line(&key),
                message: format!("{key} is not a tool that urepo knows"),
                fix: if close.is_empty() {
                    add
                } else {
                    format!("write {}, or {add}", either(&close))
                },
            }
        })
        .collect()
}

/// Whether `[tools]` pins the program `name`.
fn pins(config: &Config, name: &str) -> bool {
    config.tools.iter().any(|tool| tool.name == name)
}

/// The tasks of the file of `project` that wait for each other through
/// `after` in the same project, one problem for each such ring.
fn waits(config: &Config, project: &str, tasks: &BTreeMap<String, TaskConfig>) -> Vec<Problem> {
    let path = |task: &str| format!("project.{project}.task.{task}");
    let line = |task: &str| config.line(&format!("{}.after", path(task)));
    let waits_for = |task: &str| -> Vec<&str> {
        tasks[task]
            .after
            .iter()
            .flatten()
            .map(String::as_str)
            .filter(|after| tasks.contains_key(*after))
            .collect()
    };
    let mut starts: Vec<&str> = tasks.keys().map(String::as_str).collect();
    starts.sort_by_key(|task| (line(task), *task));
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut problems = Vec::new();
    for start in starts {
        let Some(ring) = ring(start, &waits_for) else {
            continue;
        };
        if ring.iter().any(|task| seen.contains(task)) {
            continue;
        }
        seen.extend(ring.iter().copied());
        let first = ring
            .iter()
            .position(|task| *task == start)
            .unwrap_or_default();
        let ring: Vec<&str> = ring[first..]
            .iter()
            .chain(&ring[..first])
            .copied()
            .collect();
        let named: Vec<String> = ring
            .iter()
            .map(|task| format!("{project}:{task}"))
            .collect();
        let message = if named.len() == 1 {
            format!("{} waits for itself", named[0])
        } else {
            format!("{} wait for each other", all(&named))
        };
        let removals: Vec<String> = ring
            .iter()
            .enumerate()
            .map(|(index, task)| {
                let next = ring[(index + 1) % ring.len()];
                format!("\"{next}\" from {}.after", path(task))
            })
            .collect();
        let fix = match removals.split_last() {
            Some((last, rest)) if !rest.is_empty() => {
                format!("remove {}, or {last}", rest.join(", "))
            }
            _ => format!("remove {}", removals.join("")),
        };
        problems.push(Problem {
            line: line(start),
            message,
            fix,
        });
    }
    problems
}

/// The problems of `after` of each deploy table: a name that is not a
/// project that is deployed, and deploys that wait for each other.
fn deploys_after(config: &Config) -> Vec<Problem> {
    let after = |project: &str| -> Vec<&str> {
        config
            .projects
            .get(project)
            .and_then(|written| written.deploy.as_ref())
            .map(|deploy| deploy.after.iter().map(String::as_str).collect())
            .unwrap_or_default()
    };
    let deployed = |project: &str| {
        config
            .projects
            .get(project)
            .is_some_and(|written| written.deploy.is_some())
    };
    let mut problems = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for project in config.projects.keys() {
        let key = format!("project.{project}.deploy.after");
        for name in after(project) {
            if !deployed(name) {
                problems.push(Problem {
                    line: config.line(&key),
                    message: format!("{key} names {name}, which is not a project that is deployed"),
                    fix: format!("remove \"{name}\" from {key}"),
                });
            }
        }
        let waits_for = |project: &str| -> Vec<&str> {
            after(project)
                .into_iter()
                .filter(|name| deployed(name))
                .collect()
        };
        let Some(ring) = ring(project, &waits_for) else {
            continue;
        };
        if ring.iter().any(|name| seen.contains(name)) {
            continue;
        }
        seen.extend(ring.iter().copied());
        let named: Vec<String> = ring
            .iter()
            .map(|name| format!("the deploy of {name}"))
            .collect();
        let message = if named.len() == 1 {
            format!("{} waits for itself", named[0])
        } else {
            format!("{} wait for each other", all(&named))
        };
        let next = ring.get(1).copied().unwrap_or(project);
        problems.push(Problem {
            line: config.line(&key),
            message,
            fix: format!("remove \"{next}\" from {key}"),
        });
    }
    problems
}

/// The tasks of a ring through `start`, in the order that each waits for
/// the next, or `None` when `start` is on no ring.
fn ring<'task>(
    start: &'task str,
    waits_for: &impl Fn(&str) -> Vec<&'task str>,
) -> Option<Vec<&'task str>> {
    let mut path = vec![start];
    let mut next = vec![waits_for(start)];
    let mut done: BTreeSet<&str> = BTreeSet::new();
    while let Some(choices) = next.last_mut() {
        let Some(task) = choices.pop() else {
            if let Some(task) = path.pop() {
                done.insert(task);
            }
            next.pop();
            continue;
        };
        if task == start {
            return Some(path);
        }
        if path.contains(&task) || done.contains(task) {
            continue;
        }
        path.push(task);
        next.push(waits_for(task));
    }
    None
}

/// `names` as a list that ends with `and`, such as `a, b, and c`.
pub(crate) fn all(names: &[String]) -> String {
    join(names, "and")
}

/// `names` as a list that ends with `or`, such as `a, b, or c`.
pub(crate) fn either(names: &[impl AsRef<str>]) -> String {
    join(names, "or")
}

fn join(names: &[impl AsRef<str>], last_word: &str) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first, second] => format!("{first} {last_word} {second}"),
        [rest @ .., last] => format!("{}, {last_word} {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse_known;

    fn known() -> Known {
        Known {
            languages: vec!["rust".to_owned(), "python".to_owned()],
            deploys: vec!["railway".to_owned()],
            tools: vec!["node".to_owned(), "uv".to_owned()],
        }
    }

    fn problems(text: &str) -> String {
        let text = format!("name = \"acme\"\nurepo = \"1.0.0\"\nenvironments = [\"dev\"]\n{text}");
        match parse_known(&text, &known()) {
            Ok(_) => panic!("the text was accepted"),
            Err(error) => error.to_string(),
        }
    }

    #[test]
    fn three_tasks_that_wait_in_a_ring_name_each_link() {
        let text = "[project.a.task.x]\nrun = \"x\"\nafter = [\"y\"]\n[project.a.task.y]\nrun = \"y\"\nafter = [\"z\"]\n[project.a.task.z]\nrun = \"z\"\nafter = [\"x\", \"^z\"]\n";
        assert_eq!(
            problems(text),
            "urepo.toml:6: a:x, a:y, and a:z wait for each other\n  fix: remove \"y\" from project.a.task.x.after, \"z\" from project.a.task.y.after, or \"x\" from project.a.task.z.after"
        );
    }

    #[test]
    fn after_of_a_deploy_names_only_deployed_projects_and_makes_no_ring() {
        let text = "[project.a.deploy]\nuse = \"railway\"\nafter = [\"d\"]\n[project.d]\nlang = \"python\"\n";
        assert_eq!(
            problems(text),
            "urepo.toml:6: project.a.deploy.after names d, which is not a project that is deployed\n  fix: remove \"d\" from project.a.deploy.after"
        );
        let text = "[project.a.deploy]\nuse = \"railway\"\nafter = [\"b\"]\n[project.b.deploy]\nuse = \"railway\"\nafter = [\"a\"]\n";
        assert_eq!(
            problems(text),
            "urepo.toml:6: the deploy of a and the deploy of b wait for each other\n  fix: remove \"b\" from project.a.deploy.after"
        );
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\nenvironments = [\"dev\"]\n[project.a.deploy]\nuse = \"railway\"\nafter = [\"b\"]\n[project.b]\ndeploy = \"railway\"\n";
        let config = parse_known(text, &known()).unwrap();
        let deploy = config.projects["a"].deploy.as_ref().unwrap();
        assert_eq!(deploy.after, ["b"]);
        assert!(
            deploy.settings.is_empty(),
            "after is no key of the extension"
        );
    }

    #[test]
    fn a_task_that_waits_for_itself_is_a_problem() {
        assert_eq!(
            problems("[project.a.task.x]\nrun = \"x\"\nafter = [\"x\"]\n"),
            "urepo.toml:6: a:x waits for itself\n  fix: remove \"x\" from project.a.task.x.after"
        );
    }

    #[test]
    fn tasks_that_wait_in_a_line_are_no_problem() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\n[project.a.task.x]\nrun = \"x\"\nafter = [\"y\"]\n[project.a.task.y]\nrun = \"y\"\nafter = [\"^y\", \"d:y\"]\n";
        assert!(parse_known(text, &known()).is_ok());
    }

    #[test]
    fn a_name_that_the_file_or_a_pinned_program_gives_is_known() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\nenvironments = [\"dev\"]\n[tools]\nurepo-lang-go = \"1.0.0\"\nurepo-deploy-fly = \"1.0.0\"\nhello = \"1.0.0\"\n[tool.hello]\nurl = \"https://example.com/hello\"\nprograms = [\"hello\"]\n[project.a]\nlang = \"go\"\ndeploy = \"fly\"\n[project.b.deploy]\nuse = \"railway\"\n";
        assert!(parse_known(text, &known()).is_ok());
    }

    #[test]
    fn a_program_with_more_words_after_its_language_gives_that_language() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\n[tools]\nurepo-lang-go-mod = \"1.0.0\"\n[project.a]\nlang = \"go\"\n";
        assert!(parse_known(text, &known()).is_ok());
    }

    #[test]
    fn a_deploy_table_that_uses_an_unknown_extension_names_its_line() {
        assert_eq!(
            problems("[project.a.deploy]\nuse = \"fly\"\n"),
            "urepo.toml:5: project.a.deploy.use names fly, which is not a deploy extension\n  fix: write railway, add a [deploy.fly] table, or pin urepo-deploy-fly in [tools]"
        );
    }

    #[test]
    fn a_tool_far_from_every_known_tool_is_to_be_added() {
        assert_eq!(
            problems("[project.a.tools]\nzig = \"0.14.0\"\n"),
            "urepo.toml:5: project.a.tools.zig is not a tool that urepo knows\n  fix: add a [tool.zig] table"
        );
    }

    #[test]
    fn a_name_that_leaves_its_folder_is_refused() {
        assert_eq!(
            problems("[project.a.task.\"../x\"]\nrun = \"x\"\n"),
            "urepo.toml:4: project.a.task.../x names \"../x\", which is not a name that you can type\n  fix: write project.a.task.../x with letters, digits, ., _, and -, starting with a letter or a digit"
        );
        for table in [
            "[tool.\"..\"]\nurl = \"u\"\nprograms = [\"p\"]\n",
            "[lang.\"a/b\".task]\nt = \"x\"\n",
            "[deploy.\".\"]\nrun = \"x\"\n",
        ] {
            assert!(
                problems(table).contains("which is not a name that you can type"),
                "{table}"
            );
        }
        assert!(is_name("build-css_2.x"));
    }

    #[test]
    fn a_list_ends_with_its_last_word() {
        assert_eq!(either(&["a"]), "a");
        assert_eq!(either(&["a", "b"]), "a or b");
        assert_eq!(either(&["a", "b", "c"]), "a, b, or c");
    }
}
