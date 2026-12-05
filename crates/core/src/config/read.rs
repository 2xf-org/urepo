//! The form of `urepo.toml`, read into a [`Config`].

use std::collections::BTreeMap;
use std::path::Path;

use toml_edit::Item;
use urepo_api::{
    CacheConfig, Config, DeployCommands, DeployConfig, Environment, FILE, LanguageConfig,
    ProjectConfig, ServicesConfig, TaskConfig, Tool, ToolSource,
};
use urepo_sys::{Error, Sys};

use crate::config::problem::ConfigError;
use crate::config::reader::{self, Reader, Section};
use crate::output::{self, Against, Refusal};

/// The keys at the top of the file.
const TOP: [&str; 14] = [
    "name",
    "urepo",
    "environments",
    "environment",
    "tools",
    "tool",
    "check",
    "cache",
    "ignore",
    "passthrough",
    "env",
    "project",
    "lang",
    "deploy",
];

/// The keys of `[environment.<name>]`.
const ENVIRONMENT: [&str; 2] = ["approve", "auto"];

/// The keys of `[check]`.
const CHECK: [&str; 2] = ["tasks", "runner"];

/// The keys of `[cache]`.
const CACHE: [&str; 2] = ["bucket", "endpoint"];

/// The keys of `[tool.<name>]`.
const TOOL: [&str; 2] = ["url", "programs"];

/// The keys of `[project.<name>]`.
const PROJECT: [&str; 7] = [
    "deploy", "needs", "without", "lang", "task", "services", "tools",
];

/// The keys of `[project.<name>.services]`.
const SERVICES: [&str; 3] = ["compose", "ports", "with"];

/// The keys of `[lang.<name>]`.
const LANGUAGE: [&str; 2] = ["detect", "task"];

/// The keys of `[deploy.<name>]`, and the keys of `[project.<name>.deploy]`
/// that are not those of its deploy extension.
const DEPLOY: [&str; 4] = ["build", "run", "verify", "keep"];

/// The keys of a task table.
const TASK: [&str; 10] = [
    "run", "after", "inputs", "outputs", "env", "secrets", "services", "shards", "retries",
    "runner",
];

/// Reads `urepo.toml` at `root`.
///
/// # Errors
///
/// [`ConfigError::Missing`] when the file is not there, and the other
/// variants when it cannot be read or breaks a rule of its form.
pub fn read(sys: &dyn Sys, root: &Path) -> Result<Config, ConfigError> {
    let bytes = match sys.read(&root.join(FILE)) {
        Ok(bytes) => bytes,
        Err(Error::NotFound { .. }) => return Err(ConfigError::Missing),
        Err(error) => {
            return Err(ConfigError::Unreadable {
                reason: error.to_string(),
            });
        }
    };
    let text = String::from_utf8(bytes).map_err(|_| ConfigError::Unreadable {
        reason: "it is not UTF-8 text".to_owned(),
    })?;
    parse(&text)
}

/// Checks that no `urepo.toml` is below the root, among `files`, the files of
/// the repository from its root.
///
/// # Errors
///
/// [`ConfigError::Nested`] for the first `urepo.toml` below the root.
pub fn check_files(files: &[String]) -> Result<(), ConfigError> {
    let nested = files
        .iter()
        .find(|file| file.ends_with(&format!("/{FILE}")));
    match nested {
        Some(path) => Err(ConfigError::Nested { path: path.clone() }),
        None => Ok(()),
    }
}

/// Reads the text of a `urepo.toml`.
///
/// # Errors
///
/// [`ConfigError::Problems`] with every problem of the text.
pub fn parse(text: &str) -> Result<Config, ConfigError> {
    let mut reader = Reader::new(text);
    let config = reader.document().map(|document| {
        let top = Reader::top(&document);
        top_level(&mut reader, &top)
    });
    let problems = reader.into_problems();
    match config {
        Some(config) if problems.is_empty() => Ok(config),
        _ => Err(ConfigError::Problems { problems }),
    }
}

fn top_level(reader: &mut Reader<'_>, top: &Section<'_>) -> Config {
    reader.known_keys(top, &TOP);
    let name = reader.string(top, "name");
    if name.is_none() && top.table.get("name").is_none() {
        reader.missing(
            top,
            "name",
            "name = \"<the name of the repository>\" at the top",
        );
    }
    let urepo = reader.string(top, "urepo");
    if urepo.is_none() && top.table.get("urepo").is_none() {
        reader.missing(
            top,
            "urepo",
            "urepo = \"<the version of urepo>\" at the top",
        );
    }
    let check = reader.section(top, "check").map(|check| {
        reader.known_keys(&check, &CHECK);
        (
            reader.strings(&check, "tasks").unwrap_or_default(),
            reader.string(&check, "runner"),
        )
    });
    let (check, runner) = check.unwrap_or_default();
    Config {
        name: name.unwrap_or_default(),
        urepo: urepo.unwrap_or_default(),
        environments: environments(reader, top),
        tools: tools(reader, top),
        sources: sources(reader, top),
        check,
        runner,
        cache: cache(reader, top),
        ignore: reader.strings(top, "ignore").unwrap_or_default(),
        env: string_table(reader, top, "env"),
        passthrough: reader.strings(top, "passthrough").unwrap_or_default(),
        languages: languages(reader, top),
        deploys: deploys(reader, top),
        projects: projects(reader, top),
    }
}

/// `environments`, with what `[environment.<name>]` decides of each.
fn environments(reader: &mut Reader<'_>, top: &Section<'_>) -> Vec<Environment> {
    let names = reader.strings(top, "environments").unwrap_or_default();
    for (index, name) in names.iter().enumerate() {
        if names[..index].contains(name) {
            reader.report(
                reader.key_line(top, "environments"),
                format!("environments names {name} two times"),
                format!("remove the second \"{name}\" from environments"),
            );
        }
    }
    let mut environments: Vec<Environment> = names
        .into_iter()
        .enumerate()
        .map(|(index, name)| Environment {
            name,
            auto: index == 0,
            approve: Vec::new(),
        })
        .collect();
    for (name, table) in reader.sections(top, "environment") {
        reader.known_keys(&table, &ENVIRONMENT);
        let Some(environment) = environments
            .iter_mut()
            .find(|environment| environment.name == name)
        else {
            reader.report(
                table.line,
                format!("environment.{name} is not one of environments"),
                format!("add \"{name}\" to environments, or remove [environment.{name}]"),
            );
            continue;
        };
        environment.approve = reader.strings(&table, "approve").unwrap_or_default();
        if let Some(auto) = reader.boolean(&table, "auto") {
            environment.auto = environment.auto || auto;
        }
    }
    environments
}

/// `[tools]`, or `[project.<name>.tools]`.
fn tools(reader: &mut Reader<'_>, section: &Section<'_>) -> Vec<Tool> {
    string_table(reader, section, "tools")
        .into_iter()
        .map(|(name, version)| Tool { name, version })
        .collect()
}

/// `[tool.<name>]`.
fn sources(reader: &mut Reader<'_>, top: &Section<'_>) -> BTreeMap<String, ToolSource> {
    let mut sources = BTreeMap::new();
    for (name, table) in reader.sections(top, "tool") {
        reader.known_keys(&table, &TOOL);
        let source = ToolSource {
            url: reader.string(&table, "url").unwrap_or_default(),
            programs: reader.strings(&table, "programs").unwrap_or_default(),
        };
        sources.insert(name.to_owned(), source);
    }
    sources
}

/// `[cache]`.
fn cache(reader: &mut Reader<'_>, top: &Section<'_>) -> Option<CacheConfig> {
    let table = reader.section(top, "cache")?;
    reader.known_keys(&table, &CACHE);
    Some(CacheConfig {
        bucket: reader.string(&table, "bucket").unwrap_or_default(),
        endpoint: reader.string(&table, "endpoint"),
    })
}

/// A table of strings at `key`, such as `[env]`.
fn string_table(
    reader: &mut Reader<'_>,
    section: &Section<'_>,
    key: &str,
) -> BTreeMap<String, String> {
    let Some(table) = reader.section(section, key) else {
        return BTreeMap::new();
    };
    let mut values = BTreeMap::new();
    for (name, _) in table.table.iter() {
        if let Some(value) = reader.string(&table, name) {
            values.insert(name.to_owned(), value);
        }
    }
    values
}

/// `[lang.<name>]`.
fn languages(reader: &mut Reader<'_>, top: &Section<'_>) -> BTreeMap<String, LanguageConfig> {
    let mut languages = BTreeMap::new();
    for (name, table) in reader.sections(top, "lang") {
        reader.known_keys(&table, &LANGUAGE);
        let language = LanguageConfig {
            detect: reader.string(&table, "detect"),
            tasks: tasks(reader, &table),
        };
        languages.insert(name.to_owned(), language);
    }
    languages
}

/// `[deploy.<name>]`.
fn deploys(reader: &mut Reader<'_>, top: &Section<'_>) -> BTreeMap<String, DeployCommands> {
    let mut deploys = BTreeMap::new();
    for (name, table) in reader.sections(top, "deploy") {
        reader.known_keys(&table, &DEPLOY);
        deploys.insert(name.to_owned(), commands(reader, &table));
    }
    deploys
}

/// The commands of a deploy table: `build`, `keep`, `run`, and `verify`.
fn commands(reader: &mut Reader<'_>, table: &Section<'_>) -> DeployCommands {
    DeployCommands {
        build: reader.run(table, "build").unwrap_or_default(),
        keep: reader.strings(table, "keep").unwrap_or_default(),
        run: reader.run(table, "run").unwrap_or_default(),
        verify: reader.run(table, "verify").unwrap_or_default(),
    }
}

/// `[project.<name>]`.
fn projects(reader: &mut Reader<'_>, top: &Section<'_>) -> BTreeMap<String, ProjectConfig> {
    let mut projects = BTreeMap::new();
    for (name, table) in reader.sections(top, "project") {
        reader.known_keys(&table, &PROJECT);
        let project = ProjectConfig {
            deploy: project_deploy(reader, &table),
            needs: reader.strings(&table, "needs").unwrap_or_default(),
            without: reader.strings(&table, "without").unwrap_or_default(),
            lang: reader.string(&table, "lang"),
            tasks: tasks(reader, &table),
            services: services(reader, &table),
            tools: tools(reader, &table),
        };
        projects.insert(name.to_owned(), project);
    }
    projects
}

/// `[project.<name>.services]`.
fn services(reader: &mut Reader<'_>, project: &Section<'_>) -> Option<ServicesConfig> {
    let table = reader.section(project, "services")?;
    reader.known_keys(&table, &SERVICES);
    Some(ServicesConfig {
        compose: reader.string(&table, "compose"),
        ports: reader.strings(&table, "ports").unwrap_or_default(),
        with: reader.strings(&table, "with").unwrap_or_default(),
    })
}

/// `deploy` of a project: the name of a deploy extension, or a table with
/// `use` and the keys of that extension, or with its own commands.
fn project_deploy(reader: &mut Reader<'_>, project: &Section<'_>) -> Option<DeployConfig> {
    let item = project.table.get("deploy")?;
    if item.is_str() {
        let extension = reader.string(project, "deploy");
        return Some(DeployConfig {
            extension,
            ..DeployConfig::default()
        });
    }
    if !item.is_table_like() {
        reader.wrong_type(project, "deploy", reader::STRING_OR_TABLE);
        return None;
    }
    let table = reader.as_section(project, "deploy", item)?;
    let extension = reader.string(&table, "use");
    let mut settings = BTreeMap::new();
    if extension.is_some() {
        for (key, _) in table.table.iter() {
            if key != "use"
                && !DEPLOY.contains(&key)
                && let Some(value) = reader.string(&table, key)
            {
                settings.insert(key.to_owned(), value);
            }
        }
    } else {
        reader.known_keys(&table, &DEPLOY);
        if !table.table.contains_key("run") {
            reader.report(
                table.line,
                format!("{} names no way to deploy", table.path),
                format!(
                    "add use = \"<extension>\" or run = \"<command>\" to [{}]",
                    table.path
                ),
            );
        }
    }
    Some(DeployConfig {
        extension,
        settings,
        commands: commands(reader, &table),
    })
}

/// The tasks of `[<section>.task]`: each is a command or a table.
fn tasks(reader: &mut Reader<'_>, section: &Section<'_>) -> BTreeMap<String, TaskConfig> {
    let mut tasks = BTreeMap::new();
    let Some(table) = reader.section(section, "task") else {
        return tasks;
    };
    for (name, item) in table.table.iter() {
        if let Some(task) = task(reader, &table, name, item) {
            tasks.insert(name.to_owned(), task);
        }
    }
    tasks
}

/// One task: a command, a list of commands, or a table.
fn task(
    reader: &mut Reader<'_>,
    tasks: &Section<'_>,
    name: &str,
    item: &Item,
) -> Option<TaskConfig> {
    if !item.is_table_like() {
        let Some(run) = reader::run_of(item) else {
            reader.wrong_type(tasks, name, "a command, a list of commands, or a table");
            return None;
        };
        return Some(TaskConfig {
            run: Some(run),
            ..TaskConfig::default()
        });
    }
    let table = reader.as_section(tasks, name, item)?;
    reader.known_keys(&table, &TASK);
    let outputs = reader.strings(&table, "outputs");
    for output in outputs.iter().flatten() {
        if output::check(&Against::default(), ".", output) == Err(Refusal::NotInside) {
            reader.report(
                reader.key_line(&table, "outputs"),
                format!(
                    "{} names {output:?}, which is not below the folder of the project",
                    table.key("outputs")
                ),
                format!(
                    "write each of {} as a path in the folder of the project, such as \"dist\"",
                    table.key("outputs")
                ),
            );
        }
    }
    Some(TaskConfig {
        run: reader.run(&table, "run"),
        after: reader.strings(&table, "after"),
        inputs: reader.strings(&table, "inputs"),
        outputs,
        env: reader.strings(&table, "env"),
        secrets: reader.strings(&table, "secrets"),
        services: reader.boolean(&table, "services"),
        shards: reader.whole(&table, "shards", 1),
        retries: reader.whole(&table, "retries", 0),
        runner: reader.string(&table, "runner"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACME: &str = include_str!("../../../../examples/acme/urepo.toml");

    fn problems(text: &str) -> String {
        match parse(text) {
            Ok(_) => panic!("the text was accepted"),
            Err(error) => error.to_string(),
        }
    }

    #[test]
    fn the_file_of_acme_reads() {
        let config = parse(ACME).unwrap();
        assert_eq!(config.name, "acme");
        assert_eq!(config.urepo, "202701.1.0");
        let names: Vec<&str> = config
            .environments
            .iter()
            .map(|environment| environment.name.as_str())
            .collect();
        assert_eq!(names, ["dev", "qa", "prod"]);
        assert!(config.environments[0].auto);
        assert!(!config.environments[1].auto);
        assert_eq!(config.check, ["build", "test", "lint"]);
        assert_eq!(config.tools.len(), 3);
        let deploy = config.projects["c"].deploy.as_ref().unwrap();
        assert_eq!(deploy.extension.as_deref(), Some("wrangler"));
    }

    #[test]
    fn the_runner_of_the_check_is_read() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\n\n[check]\ntasks = [\"test\"]\nrunner = \"large\"\n";
        let config = parse(text).unwrap();
        assert_eq!(config.runner.as_deref(), Some("large"));
        assert_eq!(parse(ACME).unwrap().runner, None);
    }

    #[test]
    fn an_unknown_key_names_the_line_and_the_nearest_key() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\n\n[chek]\ntasks = [\"test\"]\n";
        assert_eq!(
            problems(text),
            "urepo.toml:4: chek is not a key of urepo.toml\n  fix: write check"
        );
    }

    #[test]
    fn an_unknown_key_of_a_project_names_its_path() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\n\n[project.c]\ndeploys = \"wrangler\"\n";
        assert_eq!(
            problems(text),
            "urepo.toml:5: project.c.deploys is not a key of urepo.toml\n  fix: write project.c.deploy"
        );
    }

    #[test]
    fn a_key_far_from_every_known_key_is_to_be_removed() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\nworkers = 4\n";
        assert_eq!(
            problems(text),
            "urepo.toml:3: workers is not a key of urepo.toml\n  fix: remove it"
        );
    }

    #[test]
    fn a_value_of_the_wrong_type_says_what_it_wants() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\nenvironments = \"dev\"\n";
        assert_eq!(
            problems(text),
            "urepo.toml:3: environments is not a list of strings\n  fix: give environments a list of strings"
        );
    }

    #[test]
    fn a_missing_name_is_reported() {
        assert_eq!(
            problems("urepo = \"1.0.0\"\n"),
            "urepo.toml:1: name is missing\n  fix: add name = \"<the name of the repository>\" at the top"
        );
    }

    #[test]
    fn an_environment_table_must_name_an_environment() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\nenvironments = [\"dev\"]\n\n[environment.qa]\nauto = true\n";
        assert_eq!(
            problems(text),
            "urepo.toml:5: environment.qa is not one of environments\n  fix: add \"qa\" to environments, or remove [environment.qa]"
        );
    }

    #[test]
    fn text_that_is_not_toml_names_its_line() {
        let error = problems("name = \"acme\"\nurepo = \n");
        assert!(
            error.starts_with("urepo.toml:2: this is not TOML"),
            "{error}"
        );
    }

    #[test]
    fn keys_that_this_urepo_does_not_run_yet_are_read_into_their_fields() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\nenvironments = [\"dev\", \"qa\"]\n\n[environment.qa]\nauto = true\napprove = [\"mara\"]\n\n[cache]\nbucket = \"s3://b\"\n\n[project.a.deploy]\nuse = \"railway\"\nservice = \"acme-api\"\n\n[project.a.task.test]\nrun = \"pytest\"\nshards = 2\nretries = 1\nservices = true\n";
        let config = parse(text).unwrap();
        assert!(config.environments[1].auto);
        assert_eq!(config.environments[1].approve, ["mara"]);
        assert_eq!(config.cache.unwrap().bucket, "s3://b");
        let deploy = config.projects["a"].deploy.as_ref().unwrap();
        assert_eq!(deploy.extension.as_deref(), Some("railway"));
        assert_eq!(deploy.settings["service"], "acme-api");
        let test = &config.projects["a"].tasks["test"];
        assert_eq!(test.run.as_deref(), Some(&["pytest".to_owned()][..]));
        assert_eq!(
            (test.shards, test.retries, test.services),
            (Some(2), Some(1), Some(true))
        );
    }

    #[test]
    fn an_output_must_be_below_the_folder_of_its_project() {
        for output in ["..", "../a", ".", "/etc", ""] {
            let text = format!(
                "name = \"acme\"\nurepo = \"1.0.0\"\n\n[project.c.task.build]\nrun = \"npm run build\"\noutputs = [{output:?}]\n"
            );
            assert_eq!(
                problems(&text),
                format!(
                    "urepo.toml:6: project.c.task.build.outputs names {output:?}, which is not below the folder of the project\n  fix: write each of project.c.task.build.outputs as a path in the folder of the project, such as \"dist\""
                ),
                "{output}"
            );
        }
        let text =
            "name = \"acme\"\nurepo = \"1.0.0\"\n\n[project.c.task.build]\noutputs = [\"dist\"]\n";
        assert!(parse(text).is_ok());
    }

    #[test]
    fn an_environment_named_two_times_is_a_problem() {
        let text =
            "name = \"acme\"\nurepo = \"1.0.0\"\nenvironments = [\"dev\", \"qa\", \"dev\"]\n";
        assert_eq!(
            problems(text),
            "urepo.toml:3: environments names dev two times\n  fix: remove the second \"dev\" from environments"
        );
    }

    #[test]
    fn a_urepo_toml_below_the_root_is_refused() {
        let files = ["urepo.toml", "a/app.py", "a/urepo.toml"].map(str::to_owned);
        assert_eq!(
            check_files(&files).unwrap_err().to_string(),
            "a/urepo.toml is a urepo.toml below the root, and urepo reads only the one at the root\n  fix: move its content into the root urepo.toml, and remove a/urepo.toml"
        );
        assert!(check_files(&files[..2]).is_ok());
    }

    #[test]
    fn a_task_can_be_one_command() {
        let text = "name = \"acme\"\nurepo = \"1.0.0\"\n\n[lang.python.task]\ntest = \"uv run --locked pytest -q\"\n";
        let config = parse(text).unwrap();
        let test = &config.languages["python"].tasks["test"];
        assert_eq!(
            test.run.as_deref(),
            Some(&["uv run --locked pytest -q".to_owned()][..])
        );
    }
}
