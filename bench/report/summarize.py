#!/usr/bin/env python3
"""Summarise one run set (what run.sh wrote) into the result JSON that is
committed under bench/results/ (design §6), and optionally compare it with
an earlier result.

  summarize.py RUN_SET_DIR [--out FILE] [--compare PREVIOUS.json]

RUN_SET_DIR holds meta.json (run.sh) and run-1/, run-2/, ... each with
server-samples.csv (server/sampler.py) and client-samples.csv
(client/run.ts). Every metric is given as median, p10, p90, min and max
with its n; a metric that did not finish in some samples says how many.

Server metrics, per fresh start (one value per run, n = runs):
  server.memory_idle            product containers summed, median of the
                                samples in the idle phase (bytes)
  server.memory_idle.<service>  the same per container
  server.cpu_idle               product containers, CPU over the idle phase
                                in % of one core
  server.memory_peak_first_sync product sum, highest sample while the first
                                sign-in synced
  server.memory_peak_full_index the same while the full-text index was built
                                (run.sh --index-wait full)
  server.memory_users.N         --suite users: product sum, median of the
                                idle samples with N users signed in and
                                synced (N = 1 is server.memory_idle)
  server.memory_peak_users.N    highest sample while users up to N synced
  dovecot.memory_idle           the shared Dovecot on its own (not in sums;
                                absent when the product brings its own)
  host.load1_idle, host.steal_idle_pct   the host during the idle phase
Client metrics: every sample of every run (n = runs x iterations [x items]).
Image metrics (n = 1, from meta.json): image.disk_bytes (the product's images
on this host's disk, its architecture), image.download_bytes.amd64 and .arm64
(compressed layers in the registry).

--compare lists metrics that got worse by more than 10 % (memory) or 15 %
(times). It is for reading, not a gate: the exit status stays 0.
"""
import argparse
import csv
import datetime as dt
import glob
import json
import os
import statistics
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SCHEMA_ID = "rave-bench-result/1"
DOVECOT_PROJECT = "rave-bench-dovecot"


def pct(values, p):
    s = sorted(values)
    if not s:
        return None
    k = (len(s) - 1) * p / 100
    lo, hi = int(k), min(int(k) + 1, len(s) - 1)
    return s[lo] + (s[hi] - s[lo]) * (k - lo)


def stats(metric_id, unit, values, dnf=0, note=None):
    vals = [v for v in values if v is not None]
    out = {"id": metric_id, "unit": unit, "n": len(vals), "dnf": dnf + sum(1 for v in values if v is None)}
    if vals:
        r = (lambda x: round(x, 3)) if unit not in ("bytes", "count", "rows") else (lambda x: round(x, 1))
        out.update(median=r(statistics.median(vals)), p10=r(pct(vals, 10)), p90=r(pct(vals, 90)),
                   min=r(min(vals)), max=r(max(vals)))
    else:
        out.update(median=None, p10=None, p90=None, min=None, max=None)
    if note:
        out["note"] = note
    return out


def read_csv(path):
    if not os.path.exists(path):
        return []
    with open(path, newline="") as f:
        return list(csv.DictReader(f))


def server_run(rows, product_project):
    """Per-run server values from one server-samples.csv."""
    res = {}
    by_phase_ts = {}
    for r in rows:
        if r["kind"] != "container":
            continue
        by_phase_ts.setdefault((r["phase"], r["ts"]), []).append(r)

    def product_sum(phase):
        sums = []
        for (ph, _ts), rs in sorted(by_phase_ts.items(), key=lambda kv: float(kv[0][1])):
            if ph == phase:
                sums.append(sum(int(r["mem_bytes"]) for r in rs if r["project"] == product_project))
        return sums

    idle = product_sum("idle")
    if idle:
        res["server.memory_idle"] = statistics.median(idle)
    peak = product_sum("first-sync")
    if peak:
        res["server.memory_peak_first_sync"] = max(peak)
    peak = product_sum("full-index")
    if peak:
        res["server.memory_peak_full_index"] = max(peak)
    if idle:
        res["server.memory_users.1"] = res["server.memory_idle"]
    phases = {ph for ph, _ts in by_phase_ts}
    for ph in sorted(phases):
        if ph.startswith("users-idle-"):
            vals = product_sum(ph)
            if vals:
                res[f"server.memory_users.{ph.rsplit('-', 1)[1]}"] = statistics.median(vals)
        elif ph.startswith("users-sync-"):
            vals = product_sum(ph)
            if vals:
                res[f"server.memory_peak_users.{ph.rsplit('-', 1)[1]}"] = max(vals)

    idle_rows = [r for r in rows if r["kind"] == "container" and r["phase"] == "idle"]
    per = {}
    for r in idle_rows:
        key = (r["project"], r["service"] or r["name"])
        per.setdefault(key, []).append(r)
    cpu_usec, wall = 0, None
    for (project, service), rs in per.items():
        med = statistics.median(int(r["mem_bytes"]) for r in rs)
        if project == product_project:
            res[f"server.memory_idle.{service}"] = med
            rs_sorted = sorted(rs, key=lambda r: float(r["ts"]))
            cpu_usec += int(rs_sorted[-1]["cpu_usec"]) - int(rs_sorted[0]["cpu_usec"])
            span = float(rs_sorted[-1]["ts"]) - float(rs_sorted[0]["ts"])
            wall = span if wall is None else max(wall, span)
        elif project == DOVECOT_PROJECT:
            res["dovecot.memory_idle"] = med
    if wall:
        res["server.cpu_idle"] = cpu_usec / (wall * 1e6) * 100

    host = sorted((r for r in rows if r["kind"] == "host" and r["phase"] == "idle"), key=lambda r: float(r["ts"]))
    if host:
        res["host.load1_idle"] = statistics.median(float(r["load1"]) for r in host)
        span = float(host[-1]["ts"]) - float(host[0]["ts"])
        if span > 0:
            steal = int(host[-1]["steal_usec"]) - int(host[0]["steal_usec"])
            res["host.steal_idle_pct"] = steal / (span * 1e6) * 100
    pve = [float(r["pve_other_cpu"]) for r in rows if r["kind"] == "pve" and r["phase"] in ("idle", "web")]
    if pve:
        res["host.other_guests_cpu"] = max(pve)
    return res


UNITS = {
    "server.memory_idle": "bytes", "server.memory_peak_first_sync": "bytes", "dovecot.memory_idle": "bytes",
    "server.cpu_idle": "%core", "host.load1_idle": "load", "host.steal_idle_pct": "%", "host.other_guests_cpu": "cores",
}


def summarize(run_set):
    meta = json.load(open(os.path.join(run_set, "meta.json")))
    runs = sorted(glob.glob(os.path.join(run_set, "run-*")), key=lambda p: int(p.rsplit("-", 1)[1]))
    server_vals, client_vals, client_dnf, client_units, notes = {}, {}, {}, {}, []
    client_meta = {}
    for rd in runs:
        sv = server_run(read_csv(os.path.join(rd, "server-samples.csv")), meta["product_project"])
        for k, v in sv.items():
            server_vals.setdefault(k, []).append(v)
        for r in read_csv(os.path.join(rd, "client-samples.csv")):
            mid = r["metric"]
            client_units[mid] = r["unit"]
            if r["value"] == "":
                client_dnf[mid] = client_dnf.get(mid, 0) + 1
                notes.append(f"{os.path.basename(rd)} {mid} #{r['iteration']} {r['sample']}: did not finish ({r['note']})")
            else:
                client_vals.setdefault(mid, []).append(float(r["value"]))
        cm = os.path.join(rd, "client-meta.json")
        if os.path.exists(cm):
            client_meta = json.load(open(cm))

    metrics = []
    prod_images = [i for i in meta["images"] if i.get("role") == "product"]
    disk = [i.get("size_bytes") for i in prod_images]
    if prod_images and all(isinstance(d, int) for d in disk):
        metrics.append(stats("image.disk_bytes", "bytes", [sum(disk)], note=f"{len(disk)} image(s), host architecture"))
    for arch in ("amd64", "arm64"):
        dl = [(i.get("download_bytes") or {}).get(arch) for i in prod_images]
        if prod_images and all(isinstance(d, int) for d in dl):
            metrics.append(stats(f"image.download_bytes.{arch}", "bytes", [sum(dl)], note="compressed layers"))
    for k in sorted(server_vals):
        unit = UNITS.get(k, "bytes" if ".memory" in k else "")
        metrics.append(stats(k, unit, server_vals[k]))
    for k in sorted(set(client_vals) | set(client_dnf)):
        metrics.append(stats(k, client_units.get(k, "ms"), client_vals.get(k, []), client_dnf.get(k, 0)))

    result = {
        "schema": SCHEMA_ID,
        "measured_at": meta["measured_at"],
        "rave_version": meta["rave_version"],
        "product": meta["product"],
        "product_version": meta["product_version"],
        "setup": meta["setup"],
        "shared_dovecot": meta.get("shared_dovecot", True),
        "publishable": meta.get("publishable", False),
        "images": meta["images"],
        "host": meta["host"],
        "client": {
            "cpu": client_meta.get("cpu"),
            "browser": client_meta.get("browser"),
            "device": client_meta.get("device", "desktop"),
            "throttle": client_meta.get("throttle", 1),
            "location": meta.get("client_location", "bench host"),
        },
        "corpus": meta["corpus"],
        "settings": meta["settings"],
        "runs": len(runs),
        "metrics": metrics,
    }
    # A product's setup.sh may list what it installed (versions.txt in the
    # first run: "product <version>" and "<kind> <name> <version>" lines).
    vf = os.path.join(runs[0], "versions.txt") if runs else ""
    if vf and os.path.exists(vf):
        comps = [l.strip() for l in open(vf) if l.strip()]
        for l in comps:
            if l.startswith("product "):
                result["product_version"] = l.split(" ", 1)[1]
        result["components"] = [l for l in comps if not l.startswith("product ")]
    if notes:
        result["notes"] = notes[:200]
    return result


def compare(cur, prev):
    """Metrics that got worse: >10 % for memory, >15 % for times."""
    old = {m["id"]: m for m in prev.get("metrics", [])}
    worse = []
    for m in cur["metrics"]:
        o = old.get(m["id"])
        if not o or o.get("median") in (None, 0) or m.get("median") is None:
            continue
        if m["unit"] == "bytes":
            limit = 0.10
        elif m["unit"] in ("ms", "s"):
            limit = 0.15
        else:
            continue
        change = m["median"] / o["median"] - 1
        if change > limit:
            worse.append({"id": m["id"], "unit": m["unit"], "previous": o["median"], "current": m["median"],
                          "change_pct": round(change * 100, 1)})
    return worse


def validate(result):
    try:
        import jsonschema
    except ImportError:
        print("summarize: python3-jsonschema not installed, result not validated", file=sys.stderr)
        return
    schema = json.load(open(os.path.join(HERE, "schema.json")))
    jsonschema.validate(result, schema)
    print("summarize: result validates against report/schema.json", file=sys.stderr)


def human(m):
    if m["median"] is None:
        return "did not finish"
    if m["unit"] == "bytes":
        return f"{m['median'] / 2**20:.1f} MiB (p10 {m['p10'] / 2**20:.1f}, p90 {m['p90'] / 2**20:.1f})"
    return f"{m['median']} {m['unit']} (p10 {m['p10']}, p90 {m['p90']})"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("run_set")
    ap.add_argument("--out")
    ap.add_argument("--compare")
    args = ap.parse_args()
    result = summarize(args.run_set)
    if args.compare:
        prev = json.load(open(args.compare))
        worse = compare(result, prev)
        result["comparison"] = {"previous": os.path.basename(args.compare),
                                "previous_measured_at": prev.get("measured_at"), "worse": worse}
    validate(result)
    out = args.out or os.path.join(args.run_set, "summary.json")
    with open(out, "w") as f:
        json.dump(result, f, indent=1)
        f.write("\n")
    for m in result["metrics"]:
        dnf = f", {m['dnf']} did not finish" if m["dnf"] else ""
        print(f"{m['id']:<36} n={m['n']:<3} {human(m)}{dnf}")
    if args.compare:
        worse = result["comparison"]["worse"]
        print(f"\nCompared with {args.compare}: {len(worse)} metric(s) worse than the limits (informational)")
        for w in worse:
            print(f"  {w['id']}: {w['previous']} -> {w['current']} {w['unit']} (+{w['change_pct']} %)")
    print(f"\nwrote {out}")


if __name__ == "__main__":
    main()
