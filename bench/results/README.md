# Published benchmark summaries

One folder per measurement: `<date>-<rave version>/<host>/<product>-<setup>.json`
(report/schema.json), plus its raw samples and logs as `<product>-<setup>.raw.tar.zst`
when that is under about 1 MB.
Only results with `"publishable": true` (the reference host) belong here;
development hosts never publish.
