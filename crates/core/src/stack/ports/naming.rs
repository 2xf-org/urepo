//! The variables that carry a port to compose and to tasks.

use crate::model::{PortName, ProjectName};

/// The variable that carries the port `port` of the stack of `project`:
/// `UREPO_PORT_`, the project's name, `_`, and the port's name, in upper case,
/// with `/`, `-` and `.` written as `_`. The names `hub/api` and `db` give
/// `UREPO_PORT_HUB_API_DB`.
///
/// Different names can give one variable, such as `hub/api` and `hub-api`;
/// `port_assignment::assign` refuses that.
pub(crate) fn variable(project: &ProjectName, port: &PortName) -> String {
    let joined = format!("{project}_{port}");
    let mut variable = String::from("UREPO_PORT_");
    variable.extend(joined.chars().map(|character| match character {
        '/' | '-' | '.' => '_',
        other => other.to_ascii_uppercase(),
    }));
    variable
}

/// The variable that carries the compose project name of the stack of
/// `project`: `UREPO_STACK_` and the project's name, written as [`variable`]
/// writes it. The name `hub/api` gives `UREPO_STACK_HUB_API`.
pub(crate) fn stack_variable(project: &ProjectName) -> String {
    let mut variable = String::from("UREPO_STACK_");
    variable.extend(project.as_str().chars().map(|character| match character {
        '/' | '-' | '.' => '_',
        other => other.to_ascii_uppercase(),
    }));
    variable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable_of(project: &str, port: &str) -> String {
        variable(&project.parse().unwrap(), &port.parse().unwrap())
    }

    #[test]
    fn a_slash_a_hyphen_and_a_dot_become_underscores() {
        assert_eq!(variable_of("hub/api", "db"), "UREPO_PORT_HUB_API_DB");
        assert_eq!(variable_of("portal", "web-ui"), "UREPO_PORT_PORTAL_WEB_UI");
        assert_eq!(variable_of("a.b", "c"), "UREPO_PORT_A_B_C");
    }

    #[test]
    fn a_stack_variable_writes_the_project_name_the_same_way() {
        assert_eq!(
            stack_variable(&"hub/api".parse().unwrap()),
            "UREPO_STACK_HUB_API"
        );
        assert_eq!(
            stack_variable(&"axis/comparison".parse().unwrap()),
            "UREPO_STACK_AXIS_COMPARISON"
        );
    }
}
