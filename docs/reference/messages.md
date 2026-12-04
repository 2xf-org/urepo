# Messages

urepo reads and writes one JSON document that other tools may read: the store record.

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
 "urepo": "202612.3.11",
 "runner": "linux-x86_64-8cpu",
 "finished": "2026-12-01T14:02:11Z"}
```
