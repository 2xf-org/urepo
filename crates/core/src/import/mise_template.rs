//! The one template urepo can replace exactly: `{{vars.name}}`.

use std::collections::BTreeMap;

/// Replaces each `{{vars.name}}` of `text` with the value of `name` in
/// `variables`.
///
/// # Errors
///
/// Why the text cannot be translated: it holds any other template.
pub(crate) fn render(text: &str, variables: &BTreeMap<String, String>) -> Result<String, String> {
    if let Some(start) = text.find("{%").or_else(|| text.find("{#")) {
        let found: String = text[start..].chars().take(24).collect();
        return Err(format!(
            "it holds the template `{found}`, and the file format has no conditions"
        ));
    }
    let mut rendered = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        rendered.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err("it holds an unclosed `{{`".to_owned());
        };
        let expression = after[..end].trim();
        let value = expression
            .strip_prefix("vars.")
            .and_then(|name| variables.get(name));
        let Some(value) = value else {
            return Err(format!(
                "it holds the template `{{{{ {expression} }}}}`, which is not a variable of [vars] with a plain value"
            ));
        };
        rendered.push_str(value);
        rest = &after[end + 2..];
    }
    rendered.push_str(rest);
    Ok(rendered)
}

/// The name of each variable that `text` names as `{{vars.name}}`, in order.
pub(crate) fn variables_named(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };
        if let Some(name) = after[..end].trim().strip_prefix("vars.") {
            names.push(name);
        }
        rest = &after[end + 2..];
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variables() -> BTreeMap<String, String> {
        BTreeMap::from([("clippy".to_owned(), "--locked".to_owned())])
    }

    #[test]
    fn a_variable_is_replaced_with_its_value() {
        let text = render(
            "cargo clippy {{vars.clippy}} && x {{ vars.clippy }}",
            &variables(),
        );
        assert_eq!(text.unwrap(), "cargo clippy --locked && x --locked");
    }

    #[test]
    fn any_other_template_is_refused() {
        for text in [
            "{{ arg(name='x') }}",
            "{% if os() == 'linux' %}a{% endif %}",
            "{{vars.other}}",
        ] {
            assert!(render(text, &variables()).is_err(), "{text}");
        }
    }

    #[test]
    fn the_variables_a_text_names_are_listed_in_order() {
        assert_eq!(
            variables_named("{{vars.compose}} --profile {{ vars.profile }} {{ arg(name='x') }}"),
            ["compose", "profile"]
        );
    }

    #[test]
    fn text_without_a_template_is_unchanged() {
        assert_eq!(
            render("echo ${HOME}", &variables()).unwrap(),
            "echo ${HOME}"
        );
    }
}
