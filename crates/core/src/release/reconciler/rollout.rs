//! The instances of a release and the waves they are applied in.

use std::collections::BTreeSet;

use urepo_sys::Sys;

use crate::error::Error;
use crate::extension::{InstancesRequest, MessageVersion, Registry};
use crate::graph::Graph;
use crate::model::{InstanceName, Instances, ReleaseAddress, RolloutEntry};
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// One instance: its name, or `None` for the one unnamed instance.
pub(crate) type Instance = Option<InstanceName>;

/// The instances of a release, in waves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rollout {
    /// Every instance, in the order of the waves.
    pub(crate) instances: Vec<Instance>,
    /// The waves, each a list of instances, applied one after another.
    pub(crate) waves: Vec<Vec<Instance>>,
}

impl Rollout {
    /// The instances of `subject` and its waves: `instances` from the
    /// extension `use` names when it answers, from the release table
    /// otherwise, and `rollout` with `*` expanded.
    pub(crate) async fn of(
        sys: &dyn Sys,
        graph: &Graph,
        registry: &Registry,
        subject: &Subject<'_>,
    ) -> Result<Self, Error> {
        let instances = instances(sys, graph, registry, subject).await?;
        Ok(Self::expand(subject, instances)?)
    }

    /// The waves of `rollout` over `instances`. A name must be an instance
    /// and appear once; `*` is every instance no wave names; every instance
    /// must be in a wave.
    pub(crate) fn expand(
        subject: &Subject<'_>,
        instances: Vec<Instance>,
    ) -> Result<Self, ReleaseError> {
        let refuse = |reason: String| ReleaseError::Rollout {
            project: subject.project.name.clone(),
            environment: subject.environment.name.clone(),
            reason,
        };
        let mut named: BTreeSet<&InstanceName> = BTreeSet::new();
        for wave in &subject.table.rollout {
            for entry in &wave.instances {
                let RolloutEntry::Instance(name) = entry else {
                    continue;
                };
                if !instances
                    .iter()
                    .any(|instance| instance.as_ref() == Some(name))
                {
                    return Err(refuse(format!("`{name}` is not an instance")));
                }
                if !named.insert(name) {
                    return Err(refuse(format!("`{name}` is in more than one wave")));
                }
            }
        }
        let rest: Vec<Instance> = instances
            .iter()
            .filter(|instance| instance.as_ref().is_none_or(|name| !named.contains(name)))
            .cloned()
            .collect();
        let mut waves = Vec::with_capacity(subject.table.rollout.len());
        let mut rest_taken = false;
        for wave in &subject.table.rollout {
            let mut members: Vec<Instance> = Vec::new();
            for entry in &wave.instances {
                match entry {
                    RolloutEntry::Instance(name) => members.push(Some(name.clone())),
                    RolloutEntry::Rest if !rest_taken => {
                        rest_taken = true;
                        members.extend(rest.iter().cloned());
                    }
                    RolloutEntry::Rest => {}
                }
            }
            if !members.is_empty() {
                waves.push(members);
            }
        }
        if !rest_taken && let Some(left) = rest.first() {
            let name = left
                .as_ref()
                .map_or("the unnamed instance".to_owned(), |name| {
                    format!("`{name}`")
                });
            return Err(refuse(format!(
                "{name} is in no wave; add `*` to a wave for every instance not named"
            )));
        }
        let instances = waves.iter().flatten().cloned().collect();
        Ok(Self { instances, waves })
    }

    /// The positions in `instances` that `--instance` selects: the one named
    /// `instance`, or every position when it is `None`.
    pub(crate) fn select(
        &self,
        address: &ReleaseAddress,
        instance: Option<&InstanceName>,
    ) -> Result<Vec<usize>, ReleaseError> {
        let Some(instance) = instance else {
            return Ok((0..self.instances.len()).collect());
        };
        self.instances
            .iter()
            .position(|name| name.as_ref() == Some(instance))
            .map(|position| vec![position])
            .ok_or_else(|| ReleaseError::UnknownInstance {
                address: address.clone(),
                instance: instance.clone(),
            })
    }
}

/// The instances of `subject`, before waves.
async fn instances(
    sys: &dyn Sys,
    graph: &Graph,
    registry: &Registry,
    subject: &Subject<'_>,
) -> Result<Vec<Instance>, Error> {
    if let Some(name) = &subject.table.extension {
        let extension = registry
            .get(name)
            .ok_or_else(|| ReleaseError::UnknownExtension {
                project: subject.project.name.clone(),
                environment: subject.environment.name.clone(),
                extension: name.to_string(),
            })?;
        let request = InstancesRequest {
            v: MessageVersion,
            project: subject.project.name.clone(),
            environment: subject.environment.name.clone(),
        };
        if let Some(answer) = extension.instances(sys, &request).await? {
            return Ok(answer.instances.into_iter().map(Some).collect());
        }
    }
    match &subject.table.instances {
        Instances::Unnamed => Ok(vec![None]),
        Instances::Names(names) => Ok(names.iter().cloned().map(Some).collect()),
        Instances::File(path) => {
            let relative = subject.project.folder.join(path);
            let refuse = |reason: String| ReleaseError::InstancesFile {
                address: subject.address(),
                path: relative.clone(),
                reason,
            };
            let bytes = sys
                .read(&graph.workspace().folder.join(&relative))
                .map_err(|error| refuse(error.to_string()))?;
            let names: Vec<InstanceName> = serde_json::from_slice(&bytes)
                .map_err(|error| refuse(format!("it is not a JSON list of names: {error}")))?;
            Ok(names.into_iter().map(Some).collect())
        }
    }
}
