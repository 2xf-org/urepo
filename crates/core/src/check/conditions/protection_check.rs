//! Branch protection check: the main branch and the configuration are
//! protected, unless the first environment says its branch takes pushes.

use urepo_sys::Sys;

use crate::check::check::{Check, CheckName, Findings};
use crate::check::conditions::code_owners::{CodeOwners, LOCATIONS};
use crate::check::github::conditions::Conditions;
use crate::check::github::repository_facts::RepositoryFacts;
use crate::check::github::ruleset::{Enforcement, RefPatterns, Ruleset, RulesetOrigin};
use crate::check::github::unanswered::Unanswered;
use crate::config::Configuration;
use crate::graph::Graph;
use crate::model::{Workspace, relative_path};

/// The files whose changes the owners must review: the root file, a file of
/// each other folder of `.urepo` that holds configuration, and the project
/// files.
fn configuration_files(graph: Option<&Graph>) -> Vec<String> {
    let mut files = vec![
        Configuration::ROOT_FILE.to_owned(),
        ".urepo/extensions/example.toml".to_owned(),
    ];
    for project in graph.into_iter().flat_map(Graph::projects) {
        let file = relative_path::slashed(&Configuration::project_file_path(&project.folder));
        if file != Configuration::ROOT_FILE {
            files.push(file);
        }
    }
    files
}

/// Asks GitHub for the rules on the main branch and for `CODEOWNERS`.
pub(crate) async fn run(
    sys: &dyn Sys,
    workspace: &Workspace,
    graph: Option<&Graph>,
    conditions: &dyn Conditions,
    repository: Result<&RepositoryFacts, &Unanswered>,
) -> Check {
    let mut findings = Findings::default();
    if let Err(why) = inspect(sys, workspace, graph, conditions, repository, &mut findings).await {
        findings.not_checked(format!(
            "that a ruleset requires a pull request and review by the owners of the configuration, with no account exempt: {why}"
        ));
    }
    findings.into_check(CheckName::ProtectedMain)
}

async fn inspect(
    sys: &dyn Sys,
    workspace: &Workspace,
    graph: Option<&Graph>,
    conditions: &dyn Conditions,
    repository: Result<&RepositoryFacts, &Unanswered>,
    findings: &mut Findings,
) -> Result<(), Unanswered> {
    if let Some(first) = workspace
        .environments
        .iter()
        .find(|environment| environment.pushes)
    {
        let branch = first.source.as_deref().unwrap_or_default();
        findings.note(format!(
            "`{branch}` takes pushes without a pull request (`pushes` in [environment.{}]), so no rule on it is asked for: whoever can push to it can change the settings of the gates without review",
            first.name
        ));
        return Ok(());
    }
    let repository = repository.map_err(Clone::clone)?;
    let branch = workspace
        .environments
        .iter()
        .find_map(|environment| environment.source.clone())
        .unwrap_or_else(|| repository.default_branch.clone());
    let rulesets = conditions.rulesets(sys, &branch).await?;
    rules(&rulesets, &branch, &repository.default_branch, findings);
    owners(
        sys,
        conditions,
        &branch,
        &configuration_files(graph),
        findings,
    )
    .await
}

/// Whether the ruleset covers `branch`.
fn covers(ruleset: &Ruleset, branch: &str, default_branch: &str) -> bool {
    let Some(RefPatterns { include, exclude }) = &ruleset.refs else {
        return true;
    };
    let matches = |pattern: &String| pattern_matches(pattern, branch, default_branch);
    include.iter().any(matches) && !exclude.iter().any(matches)
}

fn pattern_matches(pattern: &str, branch: &str, default_branch: &str) -> bool {
    match pattern {
        "~ALL" => true,
        "~DEFAULT_BRANCH" => branch == default_branch,
        _ => globset::GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
            .is_ok_and(|glob| {
                glob.compile_matcher()
                    .is_match(format!("refs/heads/{branch}"))
            }),
    }
}

fn describe(ruleset: &Ruleset) -> String {
    match ruleset.origin {
        RulesetOrigin::Ruleset => format!("ruleset `{}`", ruleset.name),
        RulesetOrigin::BranchProtection => "the branch protection".to_owned(),
    }
}

/// A pull request for every change, with no account exempt, and review by
/// the code owners.
fn rules(rulesets: &[Ruleset], branch: &str, default_branch: &str, findings: &mut Findings) {
    let covering: Vec<&Ruleset> = rulesets
        .iter()
        .filter(|ruleset| covers(ruleset, branch, default_branch))
        .collect();
    let enforced: Vec<&Ruleset> = covering
        .iter()
        .copied()
        .filter(|ruleset| ruleset.enforcement == Enforcement::Active)
        .collect();
    let requiring: Vec<&Ruleset> = enforced
        .iter()
        .copied()
        .filter(|ruleset| ruleset.pull_request.is_some())
        .collect();
    let unexempt: Vec<&Ruleset> = requiring
        .iter()
        .copied()
        .filter(|ruleset| ruleset.exempt.is_empty())
        .collect();
    if requiring.is_empty() {
        let mut sentence =
            format!("no ruleset or branch protection on `{branch}` requires a pull request");
        let idle: Vec<String> = covering
            .iter()
            .filter(|ruleset| ruleset.enforcement != Enforcement::Active)
            .map(|ruleset| format!("{} is not enforced", describe(ruleset)))
            .collect();
        if !idle.is_empty() {
            sentence.push_str(&format!(" ({})", idle.join("; ")));
        }
        findings.problem(sentence);
    } else if unexempt.is_empty() {
        let exempt: Vec<String> = requiring
            .iter()
            .map(|ruleset| {
                format!(
                    "{} exempts {}",
                    describe(ruleset),
                    ruleset.exempt.join(", ")
                )
            })
            .collect();
        findings.problem(format!(
            "every rule that requires a pull request on `{branch}` exempts someone: {}; no account is exempt",
            exempt.join("; ")
        ));
    }
    let reviewing = unexempt
        .iter()
        .any(|ruleset| ruleset.pull_request.is_some_and(|rule| rule.code_owners));
    if !reviewing {
        findings.problem(format!(
            "no rule on `{branch}` requires review from code owners"
        ));
    }
}

/// `CODEOWNERS` names an owner for every configuration file.
async fn owners(
    sys: &dyn Sys,
    conditions: &dyn Conditions,
    branch: &str,
    files: &[String],
    findings: &mut Findings,
) -> Result<(), Unanswered> {
    let mut text = None;
    for location in LOCATIONS {
        if let Some(found) = conditions.file(sys, branch, location).await? {
            text = Some(found);
            break;
        }
    }
    let Some(text) = text else {
        findings.problem(format!(
            "`{branch}` has no CODEOWNERS file, so nobody owns .urepo and the project files"
        ));
        return Ok(());
    };
    let owners = CodeOwners::parse(&text);
    let unowned: Vec<&str> = files
        .iter()
        .map(String::as_str)
        .filter(|file| !owners.owns(file))
        .collect();
    if !unowned.is_empty() {
        findings.problem(format!(
            "CODEOWNERS on `{branch}` names no owner for {}",
            unowned.join(", ")
        ));
    }
    Ok(())
}
