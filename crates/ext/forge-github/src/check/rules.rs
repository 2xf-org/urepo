//! The rules of GitHub that let only `main` deploy and write the bucket:
//! each environment accepts only `main`, `main` is protected, no tag takes
//! the name `main`, and the keys of the bucket live only in environments.

use urepo_api::{Config, ForgeRule, ForgeRules};

/// The rules for the environments and the bucket of `config`, or `None`
/// when it names neither.
pub(crate) fn of(config: &Config) -> Option<ForgeRules> {
    let names: Vec<&str> = config
        .environments
        .iter()
        .map(|environment| environment.name.as_str())
        .collect();
    let bucket = config.cache.is_some();
    if names.is_empty() && !bucket {
        return None;
    }
    let mut rules = Vec::new();
    if let Some(environments) = listed(&names) {
        let accept = if names.len() == 1 {
            "accepts"
        } else {
            "accept"
        };
        rules.push(rule(
            &format!("{environments} {accept} only main"),
            "Settings, Environments, Deployment branches",
        ));
    }
    rules.push(rule(
        "main is protected, with a review and the check result required",
        "Settings, Branches",
    ));
    rules.push(rule(
        "no one can make a tag named main",
        "Settings, Rules, Rulesets",
    ));
    if bucket {
        rules.push(rule(
            "the environment main accepts only main, and holds AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY of a key that writes the bucket",
            "Settings, Environments, main",
        ));
        if let [first, others @ ..] = names.as_slice() {
            let readers = listed(others)
                .map(|others| format!(", and {others} one that reads it"))
                .unwrap_or_default();
            rules.push(rule(
                &format!(
                    "{first} holds a key that writes the bucket{readers}, with the same names"
                ),
                "Settings, Environments, Environment secrets",
            ));
        }
        rules.push(rule(
            "no secret of the repository has the name of a key of the bucket",
            "Settings, Secrets and variables, Actions",
        ));
    }
    let what = match (names.is_empty(), bucket) {
        (false, false) => "Only main deploys",
        (true, true) => "Only main writes the bucket",
        _ => "Only main deploys and writes the bucket",
    };
    Some(ForgeRules {
        heading: format!("{what} when GitHub holds these rules:"),
        rules,
    })
}

/// `names` as a list in a sentence, or `None` when it is empty.
fn listed(names: &[&str]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some((*one).to_owned()),
        [first, second] => Some(format!("{first} and {second}")),
        [others @ .., last] => Some(format!("{}, and {last}", others.join(", "))),
    }
}

fn rule(rule: &str, place: &str) -> ForgeRule {
    ForgeRule {
        rule: rule.to_owned(),
        place: place.to_owned(),
    }
}
