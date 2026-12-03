# Messages

A local extension answers questions via commands listed in `[commands]`. `urepo` executes each command with `sh -c` in the workspace root, the release's checkout for `plan` and `apply`, writes one JSON request to standard input, and reads one JSON answer from standard output. Non-zero exit codes fail with standard error as the message.

## Rules

- Every message carries `"v": 1`; any other version is rejected.
- Requests include `"ask"`; answers do not, and unknown keys in answers are rejected.
- Paths are workspace-relative using `/`, with `.` for the root folder. Absolute paths or `..` escapes are rejected.
- An unnamed release instance is written `""`.

## discover

<!-- message: discover request -->
```json
{"v": 1, "ask": "discover", "root": "/work/cloud"}
```

<!-- message: discover answer -->
```json
{"v": 1,
 "read": ["Cargo.toml", "Cargo.lock"],
 "projects": [{"path": "packages/core", "depends": [],
               "after": [{"project": ".", "task": "install"}]}]}
```

`after` is optional (default `[]`). Each entry names a discovered project folder and task that every task inferred by this extension for the project waits on.

## tasks

<!-- message: tasks request -->
```json
{"v": 1, "ask": "tasks", "project": "packages/core"}
```

<!-- message: tasks answer -->
```json
{"v": 1,
 "tasks": {"test": {"run": ["cargo test -p core"],
                    "inputs": [".", "^"],
                    "outputs": []}}}
```

## inputs

<!-- message: inputs request -->
```json
{"v": 1, "ask": "inputs", "task": "core:test", "project": "packages/core"}
```

<!-- message: inputs answer -->
```json
{"v": 1, "files": ["Cargo.lock"], "values": {"features": "a,b"}, "present": []}
```

`files` names workspace-relative files whose contents join the key; a folder adds every file of its tree, which stops at nested projects and follows git's ignore rules like a project's own. `present` is optional (default `[]`). It lists workspace-relative paths that must exist on disk for a cached record to count as current; if any listed path is missing, `urepo` marks the task stale and reruns it.

## instances

<!-- message: instances request -->
```json
{"v": 1, "ask": "instances", "project": "portal", "environment": "prod"}
```

<!-- message: instances answer -->
```json
{"v": 1, "instances": ["demo", "clinic-a", "clinic-b"]}
```

`current`, `plan` and `apply` name the project's folder, `path`, and `root`, the absolute workspace root of the checkout the release runs in: for `plan` and `apply`, a checkout of the target commit, so what they deploy is that commit's files; for `current`, the workspace itself. A local extension's command for them runs in `root`.

## current

<!-- message: current request -->
```json
{"v": 1, "ask": "current", "project": "hub", "root": "/work/cloud", "path": "apps/hub",
 "environment": "prod", "instance": ""}
```

<!-- message: current answer -->
```json
{"v": 1, "commit": "5b02a91c77e0"}
```

## plan

<!-- message: plan request -->
```json
{"v": 1, "ask": "plan", "project": "hub", "root": "/tmp/release/cloud", "path": "apps/hub",
 "environment": "prod", "instance": "", "from": "5b02a91c77e0", "to": "7c1e0d4a9b1f"}
```

<!-- message: plan answer -->
```json
{"v": 1,
 "steps": [{"on": "Hub Backend", "do": "change", "what": "image", "undo": "previous image"},
           {"on": "Hub Backend", "do": "run", "what": "2 migrations", "undo": "none"}]}
```

## apply

<!-- message: apply request -->
```json
{"v": 1, "ask": "apply", "project": "hub", "root": "/tmp/release/cloud", "path": "apps/hub",
 "environment": "prod", "instance": "", "commit": "7c1e0d4a9b1f",
 "images": {"api": "sha256:41d7c3f9a2b6"}}
```

<!-- message: apply answer -->
```json
{"v": 1, "ok": true}
```

## Store record

Success records in the local and S3 store use this JSON shape. A record is readable only while both `outputs` and `log` blobs exist in the same store.

<!-- message: record -->
```json
{"v": 1,
 "key": "b3:2c70e12b7a0646f92279f427c7b38e7334d8e5389cff167a1dc30e73f826b683",
 "task": "hub/api:test",
 "outputs": "b3:7b8c56be0a5f71be141f0cfaa9195e2ff8d1ef89e380560b579a82fd841429c1",
 "log": "b3:836ff184e7b41b1e13cb5fd89fa1de98dbbab99e9d2918913ff43b86a5c7c213",
 "seconds": 112.4,
 "urepo": "202612.3.2",
 "runner": "linux-x86_64-8cpu",
 "finished": "2026-12-01T14:02:11Z"}
```
