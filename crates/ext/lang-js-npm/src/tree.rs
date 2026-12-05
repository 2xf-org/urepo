//! The lines of an indented file, such as `pnpm-lock.yaml`, `yarn.lock`, or
//! `pnpm-workspace.yaml`, as a tree.
//!
//! It reads the part of YAML that these files use: a key with a block below
//! it (`key:`), a key with a value (`key: value`), and an item of a list
//! (`- value`). It also reads a line of a Yarn classic lockfile, where a
//! space parts the key from its value (`version "1.0.0"`). A value of one
//! line, such as `{integrity: sha512-...}`, stays as it is written.

/// One line, and the lines that it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Node {
    /// The key as it is written, with its quotes, or `-` for an item.
    pub(crate) key: String,
    /// The value after the key, without its quotes.
    pub(crate) value: Option<String>,
    /// The lines below it that are indented more.
    pub(crate) children: Vec<Node>,
}

impl Node {
    /// The key without its quotes.
    pub(crate) fn name(&self) -> String {
        unquote(&self.key)
    }

    /// Each name of a key that lists several, without quotes: Yarn 1
    /// quotes each name, as in `"a@^1.0.0", "a@^1.1.0"`, and Yarn 2 the
    /// whole list, as in `"a@npm:^1.0.0, a@npm:^1.1.0"`.
    pub(crate) fn names(&self) -> Vec<String> {
        split_outside_quotes(&self.key, ',')
            .into_iter()
            .flat_map(|part| {
                unquote(part.trim())
                    .split(", ")
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .filter(|part| !part.is_empty())
            .collect()
    }

    /// The child whose name is `name`.
    pub(crate) fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|child| child.name() == name)
    }

    /// The value of the child whose name is `name`.
    pub(crate) fn value_of(&self, name: &str) -> Option<&str> {
        self.child(name)?.value.as_deref()
    }

    /// The node and everything below it, as one text that changes when any
    /// of it changes.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        self.write(0, &mut text);
        text
    }

    fn write(&self, depth: usize, text: &mut String) {
        text.push_str(&"  ".repeat(depth));
        text.push_str(&self.key);
        if let Some(value) = &self.value {
            text.push_str(": ");
            text.push_str(value);
        }
        text.push('\n');
        for child in &self.children {
            child.write(depth + 1, text);
        }
    }
}

/// The lines of `text` at the top, each with the lines that it holds.
pub(crate) fn parse(text: &str) -> Vec<Node> {
    let mut top: Vec<Node> = Vec::new();
    let mut open: Vec<(usize, Node)> = Vec::new();
    for line in text.lines() {
        let content = strip_comment(line).trim_end();
        let trimmed = content.trim_start();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        let indent = content.len() - trimmed.len();
        while open.last().is_some_and(|(depth, _)| *depth >= indent) {
            close(&mut open, &mut top);
        }
        open.push((indent, node(trimmed)));
    }
    while !open.is_empty() {
        close(&mut open, &mut top);
    }
    top
}

/// The top node named `name` among `nodes`.
pub(crate) fn find<'a>(nodes: &'a [Node], name: &str) -> Option<&'a Node> {
    nodes.iter().find(|node| node.name() == name)
}

/// The items of a list: the `- value` lines below `node`, or the items of a
/// list on one line, such as `[a, b]`.
pub(crate) fn items(node: &Node) -> Vec<String> {
    if let Some(inner) = node
        .value
        .as_deref()
        .and_then(|value| value.strip_prefix('['))
        .and_then(|value| value.strip_suffix(']'))
    {
        return split_outside_quotes(inner, ',')
            .into_iter()
            .map(|item| unquote(item.trim()))
            .filter(|item| !item.is_empty())
            .collect();
    }
    node.children
        .iter()
        .filter(|child| child.key == "-")
        .filter_map(|child| child.value.clone())
        .collect()
}

fn close(open: &mut Vec<(usize, Node)>, top: &mut Vec<Node>) {
    if let Some((_, node)) = open.pop() {
        match open.last_mut() {
            Some((_, parent)) => parent.children.push(node),
            None => top.push(node),
        }
    }
}

/// One line without its indent.
fn node(line: &str) -> Node {
    if line == "-" {
        return Node {
            key: "-".to_owned(),
            ..Node::default()
        };
    }
    if let Some(rest) = line.strip_prefix("- ") {
        return Node {
            key: "-".to_owned(),
            value: Some(unquote(rest.trim())),
            children: Vec::new(),
        };
    }
    if let Some(key) = line.strip_suffix(':') {
        return Node {
            key: key.to_owned(),
            ..Node::default()
        };
    }
    let (key, value) = match separator(line) {
        Some((at, width)) => (&line[..at], Some(unquote(line[at + width..].trim()))),
        None => (line, None),
    };
    Node {
        key: key.to_owned(),
        value,
        children: Vec::new(),
    }
}

/// Where the key of `line` ends, and the width of what parts it from the
/// value: `: ` in YAML, or else the first space outside quotes.
fn separator(line: &str) -> Option<(usize, usize)> {
    let mut quote = None;
    let mut space = None;
    let bytes = line.as_bytes();
    for (at, byte) in bytes.iter().enumerate() {
        match (quote, byte) {
            (Some(open), _) if *byte == open => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(*byte),
            (None, b':') if bytes.get(at + 1) == Some(&b' ') => return Some((at, 2)),
            (None, b' ') if space.is_none() => space = Some(at),
            _ => {}
        }
    }
    space.map(|at| (at, 1))
}

/// `line` without a `#` comment that starts outside quotes.
fn strip_comment(line: &str) -> &str {
    let mut quote = None;
    let mut after_space = true;
    for (at, character) in line.char_indices() {
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(character),
            (None, '#') if after_space => return &line[..at],
            _ => {}
        }
        after_space = character.is_whitespace();
    }
    line
}

/// The parts of `text` between each `separator` outside quotes.
fn split_outside_quotes(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quote = None;
    let mut start = 0;
    for (at, character) in text.char_indices() {
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(character),
            (None, _) if character == separator => {
                parts.push(&text[start..at]);
                start = at + character.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

/// `text` without the quotes around it.
fn unquote(text: &str) -> String {
    for quote in ['"', '\''] {
        if let Some(inner) = text
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return if quote == '"' {
                inner.replace("\\\"", "\"").replace("\\\\", "\\")
            } else {
                inner.replace("''", "'")
            };
        }
    }
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yaml_block_holds_its_keys_and_values() {
        let nodes = parse(
            "lockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    devDependencies:\n      vitest:\n        specifier: ^3.0.0\n        version: 3.0.1(@types/node@22.0.0)\n\npackages:\n\n  '@types/node@22.0.0':\n    resolution: {integrity: sha512-x}\n",
        );
        assert_eq!(
            find(&nodes, "lockfileVersion").unwrap().value.as_deref(),
            Some("9.0")
        );
        let vitest = find(&nodes, "importers")
            .and_then(|node| node.child("."))
            .and_then(|node| node.child("devDependencies"))
            .and_then(|node| node.child("vitest"))
            .unwrap();
        assert_eq!(
            vitest.value_of("version"),
            Some("3.0.1(@types/node@22.0.0)")
        );
        let package = find(&nodes, "packages")
            .unwrap()
            .child("@types/node@22.0.0")
            .unwrap();
        assert_eq!(
            package.value_of("resolution"),
            Some("{integrity: sha512-x}")
        );
    }

    #[test]
    fn a_yarn_classic_entry_has_several_names_and_values_after_a_space() {
        let nodes = parse(
            "# yarn lockfile v1\n\n\"ms@^2.0.0\", ms@^2.1.1:\n  version \"2.1.3\"\n  integrity sha512-abc==\n  dependencies:\n    \"@babel/x\" \"^7.0.0\"\n",
        );
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].names(), ["ms@^2.0.0", "ms@^2.1.1"]);
        let berry = parse("\"ms@npm:^2.0.0, ms@npm:^2.1.1\":\n  version: 2.1.3\n");
        assert_eq!(berry[0].names(), ["ms@npm:^2.0.0", "ms@npm:^2.1.1"]);
        assert_eq!(nodes[0].value_of("version"), Some("2.1.3"));
        assert_eq!(nodes[0].value_of("integrity"), Some("sha512-abc=="));
        let dependency = &nodes[0].child("dependencies").unwrap().children[0];
        assert_eq!(
            (dependency.name(), dependency.value.as_deref()),
            ("@babel/x".to_owned(), Some("^7.0.0"))
        );
    }

    #[test]
    fn a_list_is_items_below_its_key_or_on_one_line() {
        let nodes =
            parse("packages:\n  - 'apps/*'   # the apps\n  - \"!apps/old\"\nother: [a, 'b']\n");
        assert_eq!(items(&nodes[0]), ["apps/*", "!apps/old"]);
        assert_eq!(items(&nodes[1]), ["a", "b"]);
    }

    #[test]
    fn the_text_of_a_node_changes_with_any_line_below_it() {
        let before = parse("a:\n  b: 1\n");
        let after = parse("a:\n  b: 2\n");
        assert_ne!(before[0].text(), after[0].text());
    }
}
