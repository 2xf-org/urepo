# Messages

urepo reads and writes one JSON document that other programs can read: the store record.

## Store record

The local store and the remote store keep one record for each task that succeeded. A record is valid only while its `outputs` blob and its `log` blob are in the same store.

<!-- message: record -->
```json
{"v": 1,
 "key": "b3:2c70e12b7a0646f92279f427c7b38e7334d8e5389cff167a1dc30e73f826b683",
 "task": "hub/api:test",
 "outputs": "b3:7b8c56be0a5f71be141f0cfaa9195e2ff8d1ef89e380560b579a82fd841429c1",
 "log": "b3:836ff184e7b41b1e13cb5fd89fa1de98dbbab99e9d2918913ff43b86a5c7c213",
 "seconds": 112.4,
 "urepo": "202612.4.3",
 "runner": "linux-x86_64-8cpu",
 "finished": "2026-12-01T14:02:11Z"}
```

| Field | Value |
| --- | --- |
| `v` | The version of the record format, `1` |
| `key` | The key of the task |
| `task` | The address of the task |
| `outputs` | The hash of the archive of the outputs. It names the blob, and goes into the keys of the tasks that wait for this task |
| `log` | The hash of the output text of the task. It names the blob |
| `seconds` | The duration of the run, to the millisecond |
| `urepo` | The version of urepo that made the record |
| `runner` | The class of the machine that ran the task |
| `finished` | The time when the task finished, in RFC 3339 |
