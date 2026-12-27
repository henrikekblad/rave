#!/usr/bin/env python3
"""Where the backend starts background work: every tokio::spawn,
spawn_blocking, thread spawn and `.spawn(` call outside tests, per crate,
file and enclosing function, and the calls in main.rs that start it.

Before and after moving code into a crate (#241), the totals must match and
`--by-fn` (no crate or file, so a move does not show) must diff empty:

    scripts/dev/spawn-inventory.py            the sites, the totals, main's starts
    scripts/dev/spawn-inventory.py --by-fn    function and kind per site, sorted
    scripts/dev/spawn-inventory.py --totals   the totals only

Test code is left out: *_tests.rs, tests.rs, tests/ and test_support
files, and `#[cfg(test)]` modules inside a file.
"""
import os
import re
import sys
from collections import Counter

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "backend")

SPAWN = re.compile(
    r"\b(tokio::spawn|tokio::task::spawn_blocking|tokio::task::spawn_local|tokio::task::spawn"
    r"|std::thread::spawn|thread::spawn|spawn_blocking)\s*\(|\.(spawn|spawn_blocking)\s*\("
)
FN = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
TEST_ATTR = re.compile(r"#\[cfg\((test|any\(test\b)")
STARTS = re.compile(r"\b(spawn\w*|init\w*|start\w*)\s*\(")


def is_test_file(rel):
    base = os.path.basename(rel)
    parts = rel.split(os.sep)
    return base.endswith("_tests.rs") or base == "tests.rs" or "tests" in parts[:-1] or base.startswith("test_support")


def sites(path):
    """(line, function, kind) of each spawn outside `#[cfg(test)]` modules."""
    out = []
    func = "-"
    skip_depth = None  # brace depth at which a test module ends
    pending_test = False
    depth = 0
    with open(path, encoding="utf-8") as f:
        for n, line in enumerate(f, 1):
            code = line.split("//", 1)[0]
            if skip_depth is None and TEST_ATTR.search(code):
                pending_test = True
            if pending_test and re.search(r"\bmod\s+\w+\s*\{", code):
                skip_depth = depth
                pending_test = False
            elif pending_test and re.search(r"\bmod\s+\w+\s*;", code):
                pending_test = False
            in_test = skip_depth is not None
            if not in_test:
                m = FN.search(code)
                if m:
                    func = m.group(1)
                if not code.lstrip().startswith(("fn ", "pub fn ", "pub(crate) fn ")):
                    for s in SPAWN.finditer(code):
                        kind = s.group(1) or "." + s.group(2)
                        out.append((n, func, kind.replace("tokio::task::", "tokio::")))
            depth += code.count("{") - code.count("}")
            if in_test and depth <= skip_depth:
                skip_depth = None
    return out


def crate_of(rel):
    parts = rel.split(os.sep)
    return parts[1] if parts[0] == "crates" else "server"


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    found = []
    for top in ("src", "crates"):
        for dirpath, dirnames, filenames in os.walk(os.path.join(ROOT, top)):
            dirnames[:] = sorted(d for d in dirnames if d not in ("target", "vendor"))
            for name in sorted(filenames):
                if not name.endswith(".rs"):
                    continue
                path = os.path.join(dirpath, name)
                rel = os.path.relpath(path, ROOT)
                if is_test_file(rel) or (top == "crates" and os.sep + "src" + os.sep not in os.sep + rel):
                    continue
                for n, func, kind in sites(path):
                    found.append((crate_of(rel), rel, n, func, kind))

    totals = Counter(c for c, *_ in found)
    if mode == "--by-fn":
        for line in sorted(f"{func} {kind}" for _, _, _, func, kind in found):
            print(line)
        return
    if mode != "--totals":
        for crate, rel, n, func, kind in found:
            print(f"{crate} {rel}:{n} {func} {kind}")
        print()
        print("# main.rs: the calls that start background work")
        with open(os.path.join(ROOT, "src", "main.rs"), encoding="utf-8") as f:
            for n, line in enumerate(f, 1):
                code = line.split("//", 1)[0].strip()
                if STARTS.search(code) and not code.startswith(("fn ", "async fn ", "#")):
                    print(f"main.rs:{n} {code}")
        print()
    for crate in sorted(totals):
        print(f"total {crate} {totals[crate]}")
    print(f"total crates {sum(v for k, v in totals.items() if k != 'server')}")
    print(f"total all {sum(totals.values())}")


if __name__ == "__main__":
    main()
