//! The stand-ins of the JavaScript tools that `projects.rs` does not hold:
//! Yarn and Bun. They belong to step E3 of track P.

/// The programs.
pub(super) const PROGRAMS: &[&str] = &["node", "npm", "pnpm", "yarn", "bun"];

/// An install of Yarn or Bun makes `node_modules`, and Yarn makes
/// `.pnp.cjs` too. `yarn run build` and `bun run build` copy `index.html` to
/// `dist`.
pub(super) const BEHAVIOUR: &str = r#"if [ "$program $1" = "yarn install" ] || [ "$program $1" = "bun install" ]; then
  mkdir -p node_modules
  if [ "$program" = "yarn" ]; then touch .pnp.cjs; fi
fi
if [ "$program $1 $2" = "yarn run build" ] || [ "$program $1 $2" = "bun run build" ]; then
  mkdir -p dist && cp index.html dist/ 2>/dev/null || touch dist/index.html
fi
"#;
