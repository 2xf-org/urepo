//! The public items of a library crate, as one line each, found by following `lib.rs` through
//! its `pub use` trees and `pub mod` declarations to each definition.

use std::collections::{BTreeMap, BTreeSet};
use std::slice;

use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, Fields, ImplItem, ImplItemFn, Item, ItemEnum, ItemImpl, ItemStruct, ItemTrait,
    ItemUse, Lit, Macro, Path, Signature, Token, TraitItem, Type, Variant, Visibility,
};

use crate::modules;
use crate::source::{self, Crate, MacroTokens};

/// One public item and the lines that describe it.
#[derive(Debug)]
pub struct ApiItem {
    /// The top module that defines it, such as `store`, or `lib` for the crate root.
    pub module: String,
    /// Its public path, such as `urepo_core::Disk`.
    pub path: String,
    /// The item's line, then one line per field, variant, method and trait implementation.
    pub lines: Vec<String>,
}

/// The public items of a crate, ordered by module and then by path.
#[derive(Debug)]
pub struct Api {
    /// Every public item.
    pub items: Vec<ApiItem>,
}

impl Api {
    /// The public items of `krate`.
    #[must_use]
    pub fn of(krate: &Crate) -> Self {
        let index = Index::of(krate);
        let mut items = Vec::new();
        index.export(slice::from_ref(&krate.name), &[], &mut items);
        items.sort_by(|left, right| (&left.module, &left.path).cmp(&(&right.module, &right.path)));
        items.dedup_by(|right, left| left.path == right.path);
        Self { items }
    }

    /// The text of the committed list: each item's lines after its module, in brackets.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        for item in &self.items {
            for line in &item.lines {
                text.push_str(&format!("[{}] {line}\n", item.module));
            }
        }
        text
    }
}

/// Every module of a crate with its items, and every `impl` block with its module.
struct Index<'krate> {
    modules: BTreeMap<Vec<String>, Vec<&'krate Item>>,
    impls: Vec<(Vec<String>, &'krate ItemImpl)>,
    /// Traits the crate does not export, whose implementations are not its interface.
    private_traits: BTreeSet<String>,
}

impl<'krate> Index<'krate> {
    fn of(krate: &'krate Crate) -> Self {
        let mut index = Self {
            modules: BTreeMap::new(),
            impls: Vec::new(),
            private_traits: BTreeSet::new(),
        };
        for source in &krate.sources {
            index.add(source.module.clone(), &source.syntax.items);
        }
        index
    }

    fn add(&mut self, module: Vec<String>, items: &'krate [Item]) {
        for item in items {
            match item {
                Item::Mod(inner) => {
                    if let Some((_, content)) = &inner.content {
                        let mut path = module.clone();
                        path.push(inner.ident.to_string());
                        self.add(path, content);
                    }
                }
                Item::Impl(block) => self.impls.push((module.clone(), block)),
                Item::Trait(definition) if !is_public(&definition.vis) => {
                    self.private_traits.insert(definition.ident.to_string());
                }
                _ => {}
            }
        }
        self.modules.entry(module).or_default().extend(items);
    }

    /// Adds every public item of `module`, reached at the public path `public`.
    fn export(&self, public: &[String], module: &[String], found: &mut Vec<ApiItem>) {
        let Some(items) = self.modules.get(module) else {
            return;
        };
        for item in items {
            match item {
                Item::Use(used) if is_public(&used.vis) => {
                    for (path, binding) in modules::leaves(&used.tree) {
                        self.reexport(public, module, &path, binding.as_deref(), found);
                    }
                }
                Item::Mod(inner) if is_public(&inner.vis) => {
                    let name = inner.ident.to_string();
                    let inner_public = [public, slice::from_ref(&name)].concat();
                    let inner_module = [module, &[name]].concat();
                    found.push(ApiItem {
                        module: top(&inner_module),
                        path: inner_public.join("::"),
                        lines: vec![format!("mod {}", inner_public.join("::"))],
                    });
                    self.export(&inner_public, &inner_module, found);
                }
                _ => {
                    if let Some(name) = defined_name(item).filter(|_| item_is_public(item)) {
                        let path = [public, &[name]].concat().join("::");
                        found.push(self.describe(&path, module, item));
                    }
                }
            }
        }
    }

    /// Adds what the use leaf `path` of `module` names, reached at `public` plus `binding`.
    fn reexport(
        &self,
        public: &[String],
        module: &[String],
        path: &[String],
        binding: Option<&str>,
        found: &mut Vec<ApiItem>,
    ) {
        let Some(absolute) = self.absolute(module, path) else {
            let shown = format!("{}::{}", public.join("::"), binding.unwrap_or("*"));
            found.push(ApiItem {
                module: top(module),
                path: shown.clone(),
                lines: vec![format!("use {shown} = {}", path.join("::"))],
            });
            return;
        };
        let Some((name, owner)) = absolute.split_last() else {
            return;
        };
        if name == "*" {
            self.export(public, owner, found);
            return;
        }
        let binding = binding.unwrap_or(name);
        let path = format!("{}::{binding}", public.join("::"));
        match self.definition(owner, name) {
            Some((defining, Item::Mod(inner))) => {
                let inner_public = [public, &[binding.to_owned()]].concat();
                let inner_module = [defining.as_slice(), &[inner.ident.to_string()]].concat();
                self.export(&inner_public, &inner_module, found);
            }
            Some((defining, item)) => found.push(self.describe(&path, &defining, item)),
            None => found.push(self.generated(&path, owner)),
        }
    }

    /// The crate path that `path`, written in `module`, names, or `None` outside the crate.
    fn absolute(&self, module: &[String], path: &[String]) -> Option<Vec<String>> {
        let (first, rest) = path.split_first()?;
        match first.as_str() {
            "crate" => Some(rest.to_vec()),
            "self" => Some([module, rest].concat()),
            "super" => {
                let ups = path
                    .iter()
                    .take_while(|segment| *segment == "super")
                    .count();
                let kept = module.len().checked_sub(ups)?;
                Some([&module[..kept], &path[ups..]].concat())
            }
            name => {
                let child = [module, &[name.to_owned()]].concat();
                self.modules
                    .contains_key(&child)
                    .then(|| [module, path].concat())
            }
        }
    }

    /// The module and item that define `name` in `module`, following imports. A module of that
    /// name comes last, since a re-export of a function beside its private module of the same
    /// name means the function.
    fn definition(&self, module: &[String], name: &str) -> Option<(Vec<String>, &'krate Item)> {
        let items = self.modules.get(module)?;
        let named = |item: &&&Item| defined_name(item).as_deref() == Some(name);
        if let Some(item) = items
            .iter()
            .filter(named)
            .find(|item| !matches!(item, Item::Mod(_)))
        {
            return Some((module.to_vec(), item));
        }
        for item in items {
            let Item::Use(used) = item else {
                continue;
            };
            for (path, binding) in modules::leaves(&used.tree) {
                if binding.as_deref() == Some(name) {
                    let absolute = self.absolute(module, &path)?;
                    let (last, owner) = absolute.split_last()?;
                    return self.definition(owner, last);
                }
            }
        }
        items
            .iter()
            .find(named)
            .map(|item| (module.to_vec(), *item))
    }

    /// The lines of an item public at `path` that no item of `module` defines, so a macro called
    /// there makes it. A macro body that reads as enum variants gives one line per variant.
    fn generated(&self, path: &str, module: &[String]) -> ApiItem {
        let mut lines = Vec::new();
        for item in self.modules.get(module).into_iter().flatten() {
            let Item::Macro(called) = item else {
                continue;
            };
            if called.ident.is_some() {
                continue;
            }
            lines.push(format!(
                "item {path} (made by `{}!`)",
                tokens(&called.mac.path)
            ));
            let variants = called
                .mac
                .parse_body_with(Punctuated::<Variant, Token![,]>::parse_terminated);
            for variant in variants.into_iter().flatten() {
                lines.push(format!(
                    "variant {path}::{}{}",
                    variant.ident,
                    variant_shape(&variant)
                ));
            }
        }
        if lines.is_empty() {
            lines.push(format!("item {path} (definition not found)"));
        }
        ApiItem {
            module: top(module),
            path: path.to_owned(),
            lines,
        }
    }

    /// The lines of `item`, defined in `module` and public at `path`.
    fn describe(&self, path: &str, module: &[String], item: &Item) -> ApiItem {
        let mut lines = Vec::new();
        match item {
            Item::Struct(definition) => self.describe_struct(path, module, definition, &mut lines),
            Item::Enum(definition) => self.describe_enum(path, module, definition, &mut lines),
            Item::Trait(definition) => describe_trait(path, definition, &mut lines),
            Item::Fn(function) => lines.push(function_line(path, &function.sig)),
            Item::Type(alias) => lines.push(format!(
                "type {path}{} = {}",
                tokens(&alias.generics),
                tokens(&alias.ty)
            )),
            Item::Const(constant) => {
                lines.push(format!(
                    "const {path}: {}{}",
                    tokens(&constant.ty),
                    short_value(&constant.expr)
                ));
            }
            Item::Static(value) => lines.push(format!(
                "static {path}: {}{}",
                tokens(&value.ty),
                short_value(&value.expr)
            )),
            Item::Macro(_) => lines.push(format!("macro {path}")),
            Item::Union(_) => lines.push(format!("union {path}")),
            _ => lines.push(format!("item {path}")),
        }
        ApiItem {
            module: top(module),
            path: path.to_owned(),
            lines,
        }
    }

    fn describe_struct(
        &self,
        path: &str,
        module: &[String],
        definition: &ItemStruct,
        lines: &mut Vec<String>,
    ) {
        let hidden = definition.fields.iter().any(|field| !is_public(&field.vis));
        lines.push(format!(
            "struct {path}{}{}{}",
            tokens(&definition.generics),
            if hidden { " (private fields)" } else { "" },
            contract_attributes(&definition.attrs)
        ));
        for (index, field) in definition.fields.iter().enumerate() {
            if !is_public(&field.vis) {
                continue;
            }
            let name = field
                .ident
                .as_ref()
                .map_or_else(|| index.to_string(), ToString::to_string);
            lines.push(format!(
                "field {path}.{name}: {}{}",
                tokens(&field.ty),
                contract_attributes(&field.attrs)
            ));
        }
        self.describe_impls(path, module, &definition.ident.to_string(), lines);
    }

    fn describe_enum(
        &self,
        path: &str,
        module: &[String],
        definition: &ItemEnum,
        lines: &mut Vec<String>,
    ) {
        lines.push(format!(
            "enum {path}{}{}",
            tokens(&definition.generics),
            contract_attributes(&definition.attrs)
        ));
        for variant in &definition.variants {
            let shape = variant_shape(variant);
            lines.push(format!(
                "variant {path}::{}{shape}{}",
                variant.ident,
                contract_attributes(&variant.attrs)
            ));
        }
        self.describe_impls(path, module, &definition.ident.to_string(), lines);
    }

    /// The public methods and constants of the inherent `impl` blocks of the type `name`, and the
    /// traits implemented for it, written in its top module or where it is imported.
    fn describe_impls(&self, path: &str, module: &[String], name: &str, lines: &mut Vec<String>) {
        let mut traits = Vec::new();
        for (owner, block) in &self.impls {
            if !names_type(&block.self_ty, name) || !self.sees(owner, module, name) {
                continue;
            }
            if let Some((implemented, _)) = &block.trait_ {
                let private = implemented.segments.last().is_some_and(|segment| {
                    self.private_traits.contains(&segment.ident.to_string())
                });
                if !private {
                    traits.push(format!("impl {} for {path}", tokens(implemented)));
                }
                continue;
            }
            for member in &block.items {
                match member {
                    ImplItem::Fn(method) if is_public(&method.vis) => {
                        let method_path = format!("{path}::{}", method.sig.ident);
                        lines.push(function_line(&method_path, &method.sig));
                    }
                    ImplItem::Const(constant) if is_public(&constant.vis) => lines.push(format!(
                        "const {path}::{}: {}{}",
                        constant.ident,
                        tokens(&constant.ty),
                        short_value(&constant.expr)
                    )),
                    _ => {}
                }
            }
        }
        traits.sort();
        lines.extend(traits);
    }

    /// Whether an `impl` in `owner` is about the type `name` defined in `module`: it is in the
    /// same top module, or its module imports the name.
    fn sees(&self, owner: &[String], module: &[String], name: &str) -> bool {
        if owner.first() == module.first() {
            return true;
        }
        self.modules.get(owner).is_some_and(|items| {
            items.iter().any(|item| match item {
                Item::Use(used) => modules::leaves(&used.tree)
                    .iter()
                    .any(|(_, binding)| binding.as_deref() == Some(name)),
                _ => false,
            })
        })
    }
}

fn describe_trait(path: &str, definition: &ItemTrait, lines: &mut Vec<String>) {
    let bounds = if definition.supertraits.is_empty() {
        String::new()
    } else {
        format!(": {}", tokens(&definition.supertraits))
    };
    lines.push(format!(
        "trait {path}{}{bounds}",
        tokens(&definition.generics)
    ));
    for member in &definition.items {
        match member {
            TraitItem::Fn(method) => {
                let provided = if method.default.is_some() {
                    " (provided)"
                } else {
                    ""
                };
                let method_path = format!("{path}::{}", method.sig.ident);
                lines.push(format!(
                    "{}{provided}",
                    function_line(&method_path, &method.sig)
                ));
            }
            TraitItem::Type(alias) => lines.push(format!("type {path}::{}", alias.ident)),
            TraitItem::Const(constant) => lines.push(format!(
                "const {path}::{}: {}",
                constant.ident,
                tokens(&constant.ty)
            )),
            _ => {}
        }
    }
}

/// The fields of a variant as written after its name, with their `serde` attributes.
fn variant_shape(variant: &Variant) -> String {
    let mut fields = Vec::new();
    for field in &variant.fields {
        let name = field
            .ident
            .as_ref()
            .map(|ident| format!("{ident}: "))
            .unwrap_or_default();
        fields.push(format!(
            "{}{name}{}",
            contract_attributes(&field.attrs).trim_start(),
            tokens(&field.ty)
        ));
    }
    let fields = fields.join(", ");
    match variant.fields {
        Fields::Unit => String::new(),
        Fields::Named(_) => format!(" {{ {fields} }}"),
        Fields::Unnamed(_) => format!("({fields})"),
    }
}

/// `fn <path><generics>(<inputs>) -> <output>`, with `async` and `const` kept.
fn function_line(path: &str, signature: &Signature) -> String {
    let written = tokens(signature);
    let name = format!("fn {}", signature.ident);
    let at = written.find(&name).unwrap_or(0);
    format!("{}fn {path}{}", &written[..at], &written[at + name.len()..])
}

/// ` = <value>` for a literal of at most 60 characters, which callers may rely on as text.
fn short_value(value: &Expr) -> String {
    match value {
        Expr::Lit(literal) if !matches!(literal.lit, Lit::Str(_)) => {
            format!(" = {}", tokens(literal))
        }
        Expr::Lit(literal) => match &literal.lit {
            Lit::Str(text) if text.value().len() <= 60 => format!(" = {}", tokens(literal)),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// The `derive` and `serde` attributes of an item, which decide its JSON.
fn contract_attributes(attrs: &[Attribute]) -> String {
    attrs
        .iter()
        .filter(|attribute| {
            attribute.path().is_ident("derive") || attribute.path().is_ident("serde")
        })
        .map(|attribute| format!(" {}", tokens(attribute)))
        .collect()
}

/// Whether `ty` is the type `name`, with any generic arguments.
fn names_type(ty: &Type, name: &str) -> bool {
    match ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == name),
        _ => false,
    }
}

fn defined_name(item: &Item) -> Option<String> {
    let ident = match item {
        Item::Const(item) => &item.ident,
        Item::Enum(item) => &item.ident,
        Item::Fn(item) => &item.sig.ident,
        Item::Macro(item) => item.ident.as_ref()?,
        Item::Mod(item) => &item.ident,
        Item::Static(item) => &item.ident,
        Item::Struct(item) => &item.ident,
        Item::Trait(item) => &item.ident,
        Item::Type(item) => &item.ident,
        Item::Union(item) => &item.ident,
        _ => return None,
    };
    Some(ident.to_string())
}

fn item_is_public(item: &Item) -> bool {
    match item {
        Item::Const(item) => is_public(&item.vis),
        Item::Enum(item) => is_public(&item.vis),
        Item::Fn(item) => is_public(&item.vis),
        Item::Macro(item) => item
            .attrs
            .iter()
            .any(|attribute| attribute.path().is_ident("macro_export")),
        Item::Static(item) => is_public(&item.vis),
        Item::Struct(item) => is_public(&item.vis),
        Item::Trait(item) => is_public(&item.vis),
        Item::Type(item) => is_public(&item.vis),
        Item::Union(item) => is_public(&item.vis),
        _ => false,
    }
}

fn is_public(visibility: &Visibility) -> bool {
    matches!(visibility, Visibility::Public(_))
}

/// The top module of `module`, or `lib` for the crate root.
fn top(module: &[String]) -> String {
    module.first().cloned().unwrap_or_else(|| "lib".to_owned())
}

/// The tokens of `node` as Rust is usually written: no space inside `::`, brackets and generics,
/// before `,`, `;`, `:` and an opening bracket after a name, or after `&` and `#`.
pub(crate) fn tokens(node: &impl ToTokens) -> String {
    let mut text = node.to_token_stream().to_string();
    for (from, to) in [
        (" :: ", "::"),
        (":: ", "::"),
        (" ::", "::"),
        (" ,", ","),
        (",)", ")"),
        (" ;", ";"),
        (" :", ":"),
        ("< ", "<"),
        (" <", "<"),
        (" >", ">"),
        ("( ", "("),
        (" )", ")"),
        ("[ ", "["),
        (" ]", "]"),
        ("& ", "&"),
        ("# ", "#"),
    ] {
        while text.contains(from) {
            text = text.replace(from, to);
        }
    }
    let mut written = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        let opens = matches!(letters.peek(), Some('(' | '['));
        let after_name = written
            .chars()
            .next_back()
            .is_some_and(|last| last.is_alphanumeric() || last == '_' || last == '>');
        if letter == ' ' && opens && after_name && !written.ends_with("->") {
            continue;
        }
        written.push(letter);
    }
    written
}

/// Who names each name of a library crate, at its root and in its public modules.
#[derive(Debug)]
pub struct Usage {
    /// Each name with its module and who names it: the space-separated crate labels, `tests`, or
    /// `nothing`.
    pub rows: Vec<(String, String, String)>,
}

impl Usage {
    /// The usage of the names of `api` at the root and in its public modules, given the names
    /// that each labeled dependent crate and every test take from the crate.
    /// A name in a module is written `module::Name`.
    #[must_use]
    pub fn of(api: &Api, callers: &[(&str, &BTreeSet<String>)], tests: &BTreeSet<String>) -> Self {
        let modules: BTreeSet<&str> = api
            .items
            .iter()
            .filter(|item| {
                item.lines
                    .first()
                    .is_some_and(|line| line.starts_with("mod "))
            })
            .filter_map(|item| item.path.split_once("::").map(|(_, name)| name))
            .collect();
        let mut rows = Vec::new();
        for item in &api.items {
            let Some((_, name)) = item.path.split_once("::") else {
                continue;
            };
            let named = match name.split_once("::") {
                None if modules.contains(name) => continue,
                None => name,
                Some((module, rest)) if modules.contains(module) && !rest.contains("::") => name,
                Some(_) => continue,
            };
            let labels: Vec<&str> = callers
                .iter()
                .filter(|(_, names)| names.contains(named))
                .map(|(label, _)| *label)
                .collect();
            let users = if !labels.is_empty() {
                labels.join(" ")
            } else if tests.contains(named) {
                "tests".to_owned()
            } else {
                "nothing".to_owned()
            };
            rows.push((item.module.clone(), named.to_owned(), users));
        }
        Self { rows }
    }

    /// The names that Rust source `text` takes from the crate `krate`: the first segment after
    /// `krate::` in its `use` trees, its paths and the paths in its macro calls, and, when that
    /// segment is a module, `module::Name` for the second. A module imported on its own, as
    /// `use krate::module;`, gives `module::Name` for each path `module::Name` of the file.
    ///
    /// # Panics
    ///
    /// If `text` does not parse.
    #[must_use]
    pub fn names_in(text: &str, krate: &str) -> BTreeSet<String> {
        let (mut production, tests) = Self::names_in_split(text, krate);
        production.extend(tests);
        production
    }

    /// As [`names_in`](Self::names_in), split into `(production, test_only)` by `#[cfg(test)]`
    /// items so inline unit tests do not appear as production crate references.
    ///
    /// # Panics
    ///
    /// If `text` does not parse.
    #[must_use]
    pub fn names_in_split(text: &str, krate: &str) -> (BTreeSet<String>, BTreeSet<String>) {
        let file = syn::parse_file(text).expect("a source file must parse");
        Self::names_in_file(&file, krate)
    }

    fn names_in_file(file: &syn::File, krate: &str) -> (BTreeSet<String>, BTreeSet<String>) {
        struct Names<'krate> {
            krate: &'krate str,
            /// The modules of the crate the file imports, by the name it binds.
            modules: BTreeMap<String, String>,
            in_test: bool,
            production: BTreeSet<String>,
            tests: BTreeSet<String>,
        }
        impl Names<'_> {
            fn add(&mut self, path: &[String]) {
                let target = if self.in_test {
                    &mut self.tests
                } else {
                    &mut self.production
                };
                match path {
                    [first, name, rest @ ..] if first == self.krate => {
                        target.insert(name.clone());
                        if let Some(inner) = rest.first()
                            && name.starts_with(|letter: char| letter.is_ascii_lowercase())
                        {
                            target.insert(format!("{name}::{inner}"));
                        }
                    }
                    [first, name, ..] => {
                        if let Some(module) = self.modules.get(first) {
                            target.insert(format!("{module}::{name}"));
                        }
                    }
                    _ => {}
                }
            }
        }
        impl<'ast> Visit<'ast> for Names<'_> {
            fn visit_item(&mut self, node: &'ast Item) {
                let test = source::item_attrs(node).is_some_and(source::is_test_only);
                let previous = self.in_test;
                if test {
                    self.in_test = true;
                }
                visit::visit_item(self, node);
                self.in_test = previous;
            }
            fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
                let previous = self.in_test;
                if source::is_test_only(&node.attrs) {
                    self.in_test = true;
                }
                visit::visit_impl_item_fn(self, node);
                self.in_test = previous;
            }
            fn visit_item_use(&mut self, node: &'ast ItemUse) {
                for (path, _) in modules::leaves(&node.tree) {
                    self.add(&path);
                }
            }
            fn visit_path(&mut self, node: &'ast Path) {
                let segments: Vec<String> = node
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                self.add(&segments);
                visit::visit_path(self, node);
            }
            fn visit_macro(&mut self, node: &'ast Macro) {
                for path in MacroTokens::of(node).paths {
                    self.add(&path);
                }
                visit::visit_macro(self, node);
            }
        }
        let mut names = Names {
            krate,
            modules: BTreeMap::new(),
            in_test: false,
            production: BTreeSet::new(),
            tests: BTreeSet::new(),
        };
        let mut pending: Vec<&Item> = file.items.iter().collect();
        while let Some(item) = pending.pop() {
            match item {
                Item::Mod(inner) => {
                    pending.extend(inner.content.iter().flat_map(|(_, items)| items));
                }
                Item::Use(used) => {
                    for (path, binding) in modules::leaves(&used.tree) {
                        if let ([first, module], Some(binding)) = (path.as_slice(), binding)
                            && first == krate
                            && module.starts_with(|letter: char| letter.is_ascii_lowercase())
                        {
                            names.modules.insert(binding, module.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        names.visit_file(file);
        (names.production, names.tests)
    }

    /// The names that `sources` take from `krate`, split into `(production, test_only)`. Files
    /// reached only under `#[cfg(test)]` and `#[cfg(test)]` items inside production files go into
    /// `test_only`.
    #[must_use]
    pub fn names_in_crate(sources: &Crate, krate: &str) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut production = BTreeSet::new();
        let mut tests = BTreeSet::new();
        for file in &sources.sources {
            let (prod, test) = Self::names_in_file(&file.syntax, krate);
            if file.test_only {
                tests.extend(prod);
                tests.extend(test);
            } else {
                production.extend(prod);
                tests.extend(test);
            }
        }
        (production, tests)
    }

    /// The text of the committed table: one line per name, then the count of each kind of user.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (module, name, users) in &self.rows {
            text.push_str(&format!("{module} {name}: {users}\n"));
            *counts.entry(users.as_str()).or_default() += 1;
        }
        let total: usize = counts.values().sum();
        text.push_str(&format!("# {total} names:"));
        for (users, count) in counts {
            text.push_str(&format!(" {users} {count},"));
        }
        text.pop();
        text.push('\n');
        text
    }
}
