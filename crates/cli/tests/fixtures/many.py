#!/usr/bin/env python3
"""Writes a repository of 133 projects and about 500 tasks in the folder that
the first argument names, to time `urepo list` and `urepo run --dry-run`.

Run it from any folder: `python3 crates/cli/tests/fixtures/many.py <folder>`.
It writes a Cargo workspace of 60 crates, a uv workspace of 40 packages, and
a pnpm workspace of 33 packages. Each project needs a few earlier ones, and
each Cargo crate needs one more only for its tests. Every name is made up.
The folder is not committed: make it a git repository to time urepo in it.
"""

import sys
from pathlib import Path

from generate import PACKAGE_SCRIPTS, cargo_workspace, js_package, uv_workspace, write

CRATES = 60
PACKAGES = 40
SCRIPTS = 33


def earlier(index, prefix):
    """The names of the projects that the project `index` needs."""
    return [f"{prefix}{other}" for other in (index - 1, index - 7) if other >= 0]


def main(root):
    root.mkdir(parents=True, exist_ok=True)
    write(
        root,
        "urepo.toml",
        'name  = "many"\nurepo = "202701.1.0"\n\n[check]\ntasks = ["build", "test", "lint"]\n',
    )
    write(root, ".gitignore", "target/\nnode_modules/\n.venv/\ndist/\n")
    crates = {
        f"crate{index}": (
            earlier(index, "crate"),
            [f"crate{index - 3}"] if index >= 3 else [],
            ["tracelet"],
        )
        for index in range(CRATES)
    }
    cargo_workspace(root, "engine", crates, {"tracelet": "0.3.7"})
    packages = {f"pkg{index}": (earlier(index, "pkg"), ["numerix"]) for index in range(PACKAGES)}
    uv_workspace(root, "ml", packages, {"numerix": "1.26.4", "checkit": "2.1.0"})
    write(root, "web/package.json", '{"name": "web", "private": true}\n')
    write(root, "web/pnpm-workspace.yaml", "packages:\n  - packages/*\n")
    for index in range(SCRIPTS):
        links = [f"@web/{name}" for name in earlier(index, "lib")]
        js_package(root, f"web/packages/lib{index}", f"@web/lib{index}", links, {}, {}, PACKAGE_SCRIPTS)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: many.py <folder>")
    main(Path(sys.argv[1]))
