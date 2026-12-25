#!/usr/bin/env python3
"""Sample memory and CPU of every running container from cgroup v2, plus the
host's load, into a CSV (design §3, "Server").

  sampler.py --out samples.csv [--interval 5] [--phase-file FILE]
             [--project NAME ...] [--duration SECONDS]
             [--pve-ssh root@node --pve-node NAME --pve-self-vmid ID]
  sampler.py --pve-once --pve-ssh root@node --pve-node NAME --pve-self-vmid ID
             prints the other guests' CPU in cores once (run.sh's guard)

One row per container per sample, and one `host` row per sample:

  ts            Unix time (float)
  phase         the first line of --phase-file at that moment (run.sh writes
                startup, first-sync, settle, idle, web ... there), else ""
  kind          container | host | pve
  name          container name, "host", or "other-guests"
  project       compose project (label com.docker.compose.project)
  service       compose service (label com.docker.compose.service)
  mem_bytes     memory.current - inactive_file: what `docker stats` shows,
                and the figure the page publishes. Host: MemTotal - MemAvailable
  mem_current   memory.current (page cache included)
  anon, file    from memory.stat
  cpu_usec      cpu.stat usage_usec, cumulative. Host: busy time of all CPUs
                (user+nice+system+irq+softirq+steal) in usec, cumulative
  load1, load5  /proc/loadavg (host rows)
  steal_usec    cumulative steal time (host rows): the hypervisor's other guests
  pve_other_cpu Proxmox only (kind=pve): CPU of every other guest on the node,
                in cores (sum of cpu * cpus from `pvesh get /nodes/N/qemu` and
                /lxc), sampled every --pve-interval s over ssh. Optional; for
                the reference VM's "host busy" guard (design §4).

Container cgroups are found through /proc/<pid>/cgroup of each container's
first process, so both the systemd and the cgroupfs driver work. Stops on
SIGINT/SIGTERM or after --duration. Needs read access to /sys/fs/cgroup and
the docker CLI; root is not needed.
"""
import argparse
import csv
import json
import os
import signal
import subprocess
import sys
import time

CGROUP_ROOT = "/sys/fs/cgroup"
FIELDS = ["ts", "phase", "kind", "name", "project", "service", "mem_bytes", "mem_current", "anon", "file",
          "cpu_usec", "load1", "load5", "steal_usec", "pve_other_cpu"]
HZ = os.sysconf("SC_CLK_TCK")


def read(path):
    with open(path) as f:
        return f.read()


def kv(path):
    out = {}
    for line in read(path).splitlines():
        k, _, v = line.partition(" ")
        if v.strip().isdigit():
            out[k] = int(v)
    return out


def containers(projects):
    """[(name, project, service, cgroup dir)] of running containers."""
    try:
        ids = subprocess.run(["docker", "ps", "-q", "--no-trunc"], capture_output=True, text=True,
                             check=True, timeout=30).stdout.split()
    except (subprocess.SubprocessError, OSError) as e:
        print(f"sampler: docker ps failed: {e}", file=sys.stderr)
        return []
    if not ids:
        return []
    info = json.loads(subprocess.run(["docker", "inspect", *ids], capture_output=True, text=True,
                                     check=True, timeout=30).stdout)
    out = []
    for c in info:
        labels = c["Config"].get("Labels") or {}
        project = labels.get("com.docker.compose.project", "")
        if projects and project not in projects:
            continue
        pid = c["State"].get("Pid") or 0
        try:
            rel = next(line.split("::", 1)[1] for line in read(f"/proc/{pid}/cgroup").splitlines()
                       if line.startswith("0::"))
        except (OSError, StopIteration):
            continue
        out.append((c["Name"].lstrip("/"), project, labels.get("com.docker.compose.service", ""),
                    os.path.join(CGROUP_ROOT, rel.lstrip("/"))))
    return out


def container_row(cg):
    stat = kv(os.path.join(cg, "memory.stat"))
    current = int(read(os.path.join(cg, "memory.current")))
    cpu = kv(os.path.join(cg, "cpu.stat"))
    return {
        "mem_bytes": max(0, current - stat.get("inactive_file", 0)),
        "mem_current": current,
        "anon": stat.get("anon", ""),
        "file": stat.get("file", ""),
        "cpu_usec": cpu.get("usage_usec", ""),
    }


def host_row():
    mem = {}
    for line in read("/proc/meminfo").splitlines():
        k, v = line.split(":", 1)
        mem[k] = int(v.split()[0]) * 1024
    cpu = read("/proc/stat").splitlines()[0].split()[1:]
    user, nice, system, _idle, _iowait, irq, softirq, steal = (int(x) for x in cpu[:8])
    busy = user + nice + system + irq + softirq + steal
    load = read("/proc/loadavg").split()
    return {
        "mem_bytes": mem["MemTotal"] - mem["MemAvailable"],
        "mem_current": mem["MemTotal"] - mem["MemFree"],
        "cpu_usec": busy * 1_000_000 // HZ,
        "load1": load[0],
        "load5": load[1],
        "steal_usec": steal * 1_000_000 // HZ,
    }


def pve_other_cpu(ssh, node, self_vmid):
    """CPU of the node's other running guests in cores, or None."""
    total = 0.0
    for kind in ("qemu", "lxc"):
        try:
            out = subprocess.run(["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=5", ssh, "pvesh", "get",
                                  f"/nodes/{node}/{kind}", "--output-format", "json"],
                                 capture_output=True, text=True, check=True, timeout=30).stdout
        except (subprocess.SubprocessError, OSError) as e:
            print(f"sampler: pvesh failed: {e}", file=sys.stderr)
            return None
        for g in json.loads(out):
            if str(g.get("vmid")) == str(self_vmid) or g.get("status") != "running":
                continue
            total += float(g.get("cpu") or 0) * float(g.get("cpus") or g.get("maxcpu") or 1)
    return round(total, 3)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out")
    ap.add_argument("--pve-once", action="store_true")
    ap.add_argument("--interval", type=float, default=5.0)
    ap.add_argument("--phase-file")
    ap.add_argument("--project", action="append", default=[], help="only these compose projects (repeatable)")
    ap.add_argument("--duration", type=float, help="stop after this many seconds")
    ap.add_argument("--refresh", type=float, default=15.0, help="seconds between container list refreshes")
    ap.add_argument("--pve-ssh")
    ap.add_argument("--pve-node")
    ap.add_argument("--pve-self-vmid")
    ap.add_argument("--pve-interval", type=float, default=30.0)
    args = ap.parse_args()
    if args.pve_once:
        if not (args.pve_ssh and args.pve_node and args.pve_self_vmid):
            ap.error("--pve-once needs --pve-ssh, --pve-node and --pve-self-vmid")
        other = pve_other_cpu(args.pve_ssh, args.pve_node, args.pve_self_vmid)
        if other is None:
            sys.exit(1)
        print(other)
        return
    if not args.out:
        ap.error("--out is required")

    stop = False

    def on_signal(*_):
        nonlocal stop
        stop = True

    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)

    new = not os.path.exists(args.out) or os.path.getsize(args.out) == 0
    f = open(args.out, "a", newline="")
    w = csv.DictWriter(f, FIELDS)
    if new:
        w.writeheader()
    start = time.monotonic()
    next_tick = start
    last_refresh = last_pve = -1e9
    cs = []
    while not stop:
        now = time.monotonic()
        if args.duration and now - start >= args.duration:
            break
        if now - last_refresh >= args.refresh:
            cs = containers(set(args.project))
            last_refresh = now
        ts = f"{time.time():.3f}"
        phase = ""
        if args.phase_file:
            try:
                phase = read(args.phase_file).splitlines()[0].strip()
            except (OSError, IndexError):
                pass
        for name, project, service, cg in cs:
            try:
                row = container_row(cg)
            except OSError:
                last_refresh = -1e9  # gone: refresh the list next time
                continue
            w.writerow({"ts": ts, "phase": phase, "kind": "container", "name": name, "project": project,
                        "service": service, **row})
        w.writerow({"ts": ts, "phase": phase, "kind": "host", "name": "host", **host_row()})
        if args.pve_ssh and args.pve_node and now - last_pve >= args.pve_interval:
            last_pve = now
            other = pve_other_cpu(args.pve_ssh, args.pve_node, args.pve_self_vmid)
            if other is not None:
                w.writerow({"ts": ts, "phase": phase, "kind": "pve", "name": "other-guests", "pve_other_cpu": other})
        f.flush()
        next_tick += args.interval
        delay = next_tick - time.monotonic()
        if delay > 0:
            # Sleep in short steps so a signal stops us quickly.
            end = time.monotonic() + delay
            while not stop and time.monotonic() < end:
                time.sleep(min(0.2, end - time.monotonic()))
        else:
            next_tick = time.monotonic()
    f.close()


if __name__ == "__main__":
    main()
