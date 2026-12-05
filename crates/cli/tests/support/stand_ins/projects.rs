//! The stand-ins of the language tools. They belong to track P.

/// The programs.
pub(super) const PROGRAMS: &[&str] = &[
    "uv",
    "python",
    "pytest",
    "node",
    "npm",
    "npx",
    "pnpm",
    "cargo",
    "cargo-nextest",
];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[(
    "uv sync",
    "error: No solution found when resolving dependencies: Because there is no version of tax-rates==9.9 and d depends on tax-rates==9.9, we can conclude that d's requirements are unsatisfiable.",
)];

/// `uv sync` makes `.venv`, and an npm or pnpm install makes
/// `node_modules`. `npm run build` and `pnpm run build` copy `index.html`
/// to `dist`.
pub(super) const BEHAVIOUR: &str = r#"if [ "$program $1" = "uv sync" ]; then
  mkdir -p .venv
fi
if [ "$program $1" = "npm ci" ] || [ "$program $1" = "npm install" ] || [ "$program $1" = "pnpm install" ]; then
  mkdir -p node_modules
fi
if [ "$program $1 $2" = "npm run build" ] || [ "$program $1 $2" = "pnpm run build" ]; then
  mkdir -p dist && cp index.html dist/ 2>/dev/null || touch dist/index.html
fi
"#;
