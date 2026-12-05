//! The help of the command, and of each of its commands.

/// `urepo help`.
pub(crate) const COMMAND: &str = concat!(
    "Test and deploy the projects of a repository.\n",
    "\n",
    "Usage: urepo <command> [options]\n",
    "\n",
    "Commands:\n",
    "  run       Run tasks, and skip what did not change\n",
    "  list      Show projects and tasks\n",
    "  up        Start local services\n",
    "  down      Stop local services\n",
    "  deploy    Deploy a project to an environment\n",
    "  init      Set up urepo in a repository\n",
    "  install   Install the pinned tools\n",
    "  check     Check the configuration\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  --dry-run    Show what would happen\n",
    "  -h, --help   Show help\n",
    "  --version    Show the version\n",
    "\n",
    "Run 'urepo <command> --help' for one command.\n",
);

/// `urepo run --help`.
pub(crate) const RUN: &str = concat!(
    "Run tasks, and skip what did not change.\n",
    "\n",
    "Usage: urepo run [what] [options]\n",
    "\n",
    "Arguments:\n",
    "  what   A project's task, such as a:test\n",
    "         A project, such as a, for all of its check tasks\n",
    "         A task, such as test, in every project below this folder\n",
    "         Nothing, for every check task below this folder\n",
    "\n",
    "Options:\n",
    "  --watch      Run again when a file changes\n",
    "  --all        Run cached tasks too\n",
    "  --dry-run    Show what would run, and why\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

/// `urepo list --help`.
pub(crate) const LIST: &str = concat!(
    "Show projects and tasks.\n",
    "\n",
    "Usage: urepo list [project] [options]\n",
    "\n",
    "Arguments:\n",
    "  project   A project, such as a, with each of its links and tasks\n",
    "            A workspace, such as engine, with each of its projects\n",
    "            Nothing, for one row for each project\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

/// `urepo deploy --help`.
pub(crate) const DEPLOY: &str = concat!(
    "Deploy a project to an environment.\n",
    "\n",
    "Usage: urepo deploy [what] [options]\n",
    "\n",
    "Arguments:\n",
    "  what   A project and an environment, such as a@qa\n",
    "         all and an environment, such as all@qa, for each project that is behind\n",
    "         Nothing, to show what each environment runs\n",
    "\n",
    "Options:\n",
    "  --commit <commit>   Deploy this commit, such as 8d2c7f0 to roll back\n",
    "  --approve           Approve a deploy that waits for approval\n",
    "  --force <reason>    Deploy a commit that the environment before never ran, and record why\n",
    "  --dry-run           Show what a deploy would do, and which rule holds it\n",
    "  --json              Print the result as JSON\n",
    "  -h, --help          Show help\n",
);
