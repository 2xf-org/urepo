//! The built-in `docker` extension: one `image-<name>` build task for each declared image.
//!
//! It detects no projects, since a folder whose `urepo.toml` has an
//! `[image.N]` table is a project by its file. It answers `tasks`: the task
//! `image-<name>` builds `[image.<name>]`, and a task that runs inside the
//! image names it in `images`, so that the key of that task holds the key of
//! `image-<name>`.
//!
//! # How an image task works
//!
//! A task cannot know its own key, so the tag cannot be the key. The task
//! builds with `--iidfile`, which writes the image's id as `sha256:` and 64
//! hex digits with no newline, and tags the image with the first twelve
//! digits of that id (characters 8 to 19): the tag names what the build
//! produced, never moves, and two builds that produce the same bytes share
//! it. The repository is `<registry>/<name>` when `[store] images` is set and
//! `urepo/<name>` otherwise.
//!
//! The task's only output is `.urepo/local/image-<name>.digest` in the
//! project folder, one line holding the digest. The record's outputs archive
//! carries it, and `{image:NAME}` is resolved by reading it from the trusted
//! record. With a registry the line is the digest the registry reported for
//! the pushed tag, read back with `docker image inspect`, which lists
//! `RepoDigests` for the repository that was pushed to. With the containerd
//! image store, a tagged image lists a digest for its repository before any
//! push, so the line is filtered by the repository's name. That is the only
//! source that does not depend on the format of `docker push`'s output or on
//! BuildKit being the builder, and it works with the containerd image store.
//! Without a registry the line is the local image id, and the task is
//! `local = true`, because an id names an image that exists on one machine.
//!
//! The digest file must be ignored by git, or it would enter the tree of the
//! project and change the key after the first build. [`ProjectChecks`]
//! reports a project whose `.gitignore` files leave `.urepo/local` out.
//!
//! The build context is the project folder, unless `context` holds `^` or a
//! pattern that starts with `/`: then files outside the project folder enter
//! the image, so the context is the workspace root and a Dockerfile copies
//! paths from there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use urepo_core::check::ProjectChecks;
use urepo_core::config::{
    Configuration, FileCheck, Problem, ProblemKind, ProblemView, ProjectFile, RootFile, TaskTable,
};
use urepo_core::extension::{
    Extension, ExtensionError, MessageVersion, Question, Reply, TasksAnswer, TasksRequest,
};
use urepo_core::graph::Graph;
use urepo_core::ignore::{EntryKind, IgnoreRules};
use urepo_core::model::{ExtensionName, Image, Pattern, PlatformScope, Project, relative_path};
use urepo_sys::{Command, Sys};

use crate::asking::{self, Asking};
use crate::floating_tag;

/// Where an image task writes what it produces, in the project folder.
const OUTPUT_FOLDER: &str = ".urepo/local";

/// Supplies the task that builds each image of a project.
pub struct Docker {
    name: ExtensionName,
    root: PathBuf,
}

impl Docker {
    /// The extension for the workspace at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            name: asking::name("docker"),
            root: root.to_path_buf(),
        }
    }

    fn asking<'call>(&'call self, sys: &'call dyn Sys, question: Question) -> Asking<'call> {
        Asking {
            extension: &self.name,
            question,
            sys,
            root: &self.root,
        }
    }
}

impl ProjectChecks for Docker {
    fn check(&self, sys: &dyn Sys, project: &Project) -> Result<Vec<FileCheck>, ExtensionError> {
        let asking = self.asking(sys, Question::Tasks);
        let folder = relative_path::slashed(&project.folder);
        let images: Vec<Image> = project.images.values().cloned().collect();
        check_images(&asking, relative_path::shown(&folder), &images)
    }
}

impl Extension for Docker {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        1
    }

    fn tasks<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call TasksRequest,
    ) -> Reply<'call, TasksAnswer> {
        Box::pin(async move {
            let asking = self.asking(sys, Question::Tasks);
            let Some(declared) = Declared::read(&asking, &request.project)? else {
                return Ok(None);
            };
            let depth = if relative_path::is_root(&request.project) {
                0
            } else {
                request.project.split('/').count()
            };
            let mut tasks = BTreeMap::new();
            for image in &declared.images {
                let task = Graph::image_task_name(&image.name);
                let table = image_task(image, declared.registry.as_deref(), depth);
                tasks.insert(task, table);
            }
            Ok(Some(TasksAnswer {
                v: MessageVersion,
                tasks,
            }))
        })
    }
}

/// Checks each Dockerfile for floating base images and verifies git ignores
/// the digest output folder.
fn check_images(
    asking: &Asking<'_>,
    project: &str,
    images: &[Image],
) -> Result<Vec<FileCheck>, ExtensionError> {
    let mut files: Vec<FileCheck> = Vec::new();
    for image in images {
        let name = &image.name;
        let path = relative_path::join(project, &relative_path::slashed(&image.dockerfile));
        if files.iter().any(|file| file.path == Path::new(&path)) {
            continue;
        }
        let source = asking.text(&path)?.ok_or_else(|| {
            asking.failed(format!(
                "{path} of image {name} is not a file of the workspace"
            ))
        })?;
        files.push(FileCheck {
            path: PathBuf::from(&path),
            problems: floating_tag::floating_tags(&path, &source)
                .iter()
                .map(ProblemView::from)
                .collect(),
        });
    }
    if !images.is_empty() && !is_ignored(asking, project)? {
        let folder = relative_path::join(project, OUTPUT_FOLDER);
        files.push(FileCheck {
            path: PathBuf::from(file_of(project)),
            problems: vec![ProblemView {
                line: None,
                message: format!(
                    "the digest files of the images are written to {folder}, which git does not ignore; add .urepo/local/ to the .gitignore of {}",
                    if relative_path::is_root(project) {
                        "the workspace"
                    } else {
                        project
                    },
                ),
                kind: ProblemKind::Invalid {
                    key: "image".to_owned(),
                    reason: format!("{folder} is not ignored by git"),
                },
            }],
        });
    }
    Ok(files)
}

/// The images a project declares with default configuration applied, paired
/// with the workspace's target image registry.
struct Declared {
    images: Vec<Image>,
    registry: Option<String>,
}

impl Declared {
    /// What the files declare for `project`, or `None` when it has no file.
    fn read(asking: &Asking<'_>, project: &str) -> Result<Option<Self>, ExtensionError> {
        let root = read_root(asking)?;
        let registry = root
            .as_ref()
            .and_then(|root| root.store.images.as_deref())
            .map(|registry| registry.trim_end_matches('/').to_owned())
            .filter(|registry| !registry.is_empty());
        let file = if relative_path::is_root(project) {
            root.and_then(|root| root.project)
        } else {
            read_project_file(asking, project)?
        };
        Ok(file.map(|file| Self {
            images: images_of(file),
            registry,
        }))
    }
}

fn read_root(asking: &Asking<'_>) -> Result<Option<RootFile>, ExtensionError> {
    let root_path = Configuration::ROOT_FILE;
    match asking.text(root_path)? {
        Some(source) => RootFile::parse(&source)
            .map(Some)
            .map_err(|problems| asking.failed(format!("{root_path}: {}", describe(&problems)))),
        None => Ok(None),
    }
}

fn read_project_file(
    asking: &Asking<'_>,
    project: &str,
) -> Result<Option<ProjectFile>, ExtensionError> {
    let path = file_of(project);
    match asking.text(&path)? {
        Some(source) => ProjectFile::parse(&source)
            .map(Some)
            .map_err(|problems| asking.failed(format!("{path}: {}", describe(&problems)))),
        None => Ok(None),
    }
}

fn images_of(file: ProjectFile) -> Vec<Image> {
    file.images
        .into_iter()
        .map(|(name, table)| table.to_image(name))
        .collect()
}

/// The file that holds the tables of the project in `project`: the root file
/// for the root project.
fn file_of(project: &str) -> String {
    relative_path::slashed(&Configuration::project_file_path(Path::new(project)))
}

/// The problems of one file as one sentence.
fn describe(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|problem| match problem.line {
            Some(line) => format!("line {line}: {problem}"),
            None => problem.to_string(),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The task `image-<name>` for one declared image.
fn image_task(image: &Image, registry: Option<&str>, depth: usize) -> TaskTable {
    let name = image.name.as_str();
    let dockerfile = relative_path::slashed(&image.dockerfile);
    let rooted = image.context.iter().any(|pattern| {
        matches!(
            pattern,
            Pattern::Dependencies | Pattern::RootInclude(_) | Pattern::RootExclude(_)
        )
    });
    let context_folder = if rooted && depth > 0 {
        vec![".."; depth].join("/")
    } else {
        ".".to_owned()
    };
    let digest = format!("{OUTPUT_FOLDER}/image-{name}.digest");
    let identifier = format!("{OUTPUT_FOLDER}/image-{name}.iid");
    let raw_repository = match registry {
        Some(registry) => format!("{registry}/{name}"),
        None => format!("urepo/{name}"),
    };
    let repository = quote(&raw_repository);
    let tag = format!("{repository}:\"$(cut -c8-19 {identifier})\"");

    let mut build = format!(
        "docker build --iidfile {identifier} -f {}",
        quote(&dockerfile)
    );
    if let Some(target) = &image.target {
        build.push_str(&format!(" --target {}", quote(target)));
    }
    build.push_str(&format!(" {context_folder}"));

    let mut run = vec![
        format!("mkdir -p {OUTPUT_FOLDER}"),
        build,
        format!("docker tag \"$(cat {identifier})\" {tag}"),
    ];
    if registry.is_some() {
        let needle = format!("{raw_repository}@");
        let needle_argument = if is_plain(&needle) {
            format!("\"{needle}\"")
        } else {
            Command::quote(&needle)
        };
        run.push(format!("docker push {tag}"));
        run.push(format!(
            "docker image inspect --format '{{{{range .RepoDigests}}}}{{{{println .}}}}{{{{end}}}}' {tag} | grep -F {needle_argument} | sed 's/.*@//' | head -n 1 > {digest}"
        ));
        run.push(format!("test -s {digest}"));
    } else {
        run.push(format!("cp {identifier} {digest}"));
    }

    let mut inputs = image.context.clone();
    inputs.push(Pattern::Include(dockerfile));
    TaskTable {
        run,
        description: Some(match registry {
            Some(registry) => format!("build image {name} and push it to {registry}"),
            None => format!("build image {name}"),
        }),
        inputs: Some(inputs),
        outputs: Some(vec![digest]),
        platform: Some(PlatformScope::Host),
        local: Some(registry.is_none()),
        ..TaskTable::default()
    }
}

/// Whether `text` needs no quoting as one `sh` word.
fn is_plain(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_./:=@%+-".contains(&byte))
}

/// `text` as one word for `sh`, bare when the shell reads it as it is.
fn quote(text: &str) -> String {
    if is_plain(text) {
        text.to_owned()
    } else {
        Command::quote(text)
    }
}

/// Whether the repository's exclude file and the `.gitignore` files from the workspace
/// root down to `project` ignore the folder the digest files are written to.
fn is_ignored(asking: &Asking<'_>, project: &str) -> Result<bool, ExtensionError> {
    let folder = relative_path::unshown(project);
    let rules = IgnoreRules::above(asking.sys, asking.root, folder)
        .map_err(|error| asking.failed(error))?;
    let local = relative_path::join(folder, OUTPUT_FOLDER);
    Ok(rules.ignores(&local, EntryKind::Folder))
}
