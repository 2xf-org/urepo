//! The rules of GitHub that let only `main` deploy: each environment
//! accepts only `main`, and `main` is protected.

use urepo_api::{Config, ForgeRule, ForgeRules};

/// The rules for the environments of `config`, or `None` when it names no
/// environment.
pub(crate) fn of(config: &Config) -> Option<ForgeRules> {
    let names: Vec<&str> = config
        .environments
        .iter()
        .map(|environment| environment.name.as_str())
        .collect();
    let (accept, names) = match names.as_slice() {
        [] => return None,
        [one] => ("accepts", (*one).to_owned()),
        [first, second] => ("accept", format!("{first} and {second}")),
        [others @ .., last] => ("accept", format!("{}, and {last}", others.join(", "))),
    };
    Some(ForgeRules {
        heading: "Only main deploys when GitHub holds two rules:".to_owned(),
        rules: vec![
            ForgeRule {
                rule: format!("{names} {accept} only main"),
                place: "Settings, Environments, Deployment branches".to_owned(),
            },
            ForgeRule {
                rule: "main is protected".to_owned(),
                place: "Settings, Branches".to_owned(),
            },
        ],
    })
}
