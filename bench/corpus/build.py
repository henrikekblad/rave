#!/usr/bin/env python3
"""Build the benchmark mail corpus from the CMU Enron release (or the
synthetic tree from make-synthetic.py) as Maildirs, deterministically.

  build.py SRC OUT [--users 50] [--large 50000] [--attachments 200]

SRC is the directory holding `maildir/` (the extracted
enron_mail_20150507.tar.gz) or `maildir/` itself. OUT gets:

  OUT/mail/userNN/Maildir/...   one Maildir++ per user, ready for Dovecot
  OUT/attachments/              the attachment pack (attachments/make.py)
  OUT/manifest.json             selection rule, parameters, counts, and the
                                SHA-256 of every message written
  OUT/manifest.sha256           SHA-256 of manifest.json (goes into results)

Selection rule (design §5):
  * The N largest source mailboxes by message count (ties: SHA-256 of the
    mailbox directory name) become user01..userNN, largest first.
  * Each user keeps their folders. Source folder names are not kept (they can
    hold people's names): inbox -> INBOX, sent / sent_items / _sent_mail ->
    Sent, deleted_items -> Trash, every other folder (nested ones flattened)
    -> "Folder NN", numbered in sorted order of the source path.
  * user01 also gets the folder "Large": the first --large messages by Date
    header from all OTHER source mailboxes (selected or not), ties and
    messages without a readable date broken by SHA-256, identical bytes once.
  * --attachments messages of user01 (its own folders, not Large) get the
    attachment pack: first its --open-targets newest INBOX messages (the
    client's "open message with attachments" targets, at the top of the
    list), then the rest in SHA-256 order.
  * Messages are read (\\Seen) except ~10 % of INBOX (first SHA-256 byte < 26).
  * Maildir file names and mtimes come from the Date header, so Dovecot's
    INTERNALDATE and the UID order are the same on every load.

No real names reach OUT/manifest.json: users are userNN, folders are generic,
messages are SHA-256 only. Message bodies stay in OUT/mail (never commit it).
"""
import argparse
import base64
import email.utils
import hashlib
import json
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SCHEMA = "rave-bench-corpus/1"
NO_DATE = 2**40  # sorts after every real date
FALLBACK_MTIME = 946684800  # 2000-01-01, for files without a usable date
SPECIAL = {"inbox": "INBOX", "sent": "Sent", "sent_items": "Sent", "_sent_mail": "Sent", "deleted_items": "Trash"}


def natural_key(name):
    return [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", name)]


def header(raw, name):
    """The first value of header `name` (unfolded), or None."""
    end = raw.find(b"\n\n")
    head = raw if end < 0 else raw[:end]
    lines = head.replace(b"\r\n", b"\n").split(b"\n")
    want = name.lower().encode() + b":"
    for i, line in enumerate(lines):
        if line.lower().startswith(want):
            value = line[len(want):]
            for cont in lines[i + 1:]:
                if cont[:1] in (b" ", b"\t"):
                    value += b" " + cont.strip()
                else:
                    break
            return value.strip().decode("latin-1")
    return None


def date_ts(raw):
    value = header(raw, "Date")
    if not value:
        return None
    try:
        d = email.utils.parsedate_to_datetime(re.sub(r"\s*\([^)]*\)\s*$", "", value))
        if d.tzinfo is None:
            return None
        return int(d.timestamp())
    except (TypeError, ValueError, IndexError, OverflowError):
        return None


def scan(src):
    root = os.path.join(src, "maildir") if os.path.isdir(os.path.join(src, "maildir")) else src
    msgs = []  # (mailbox, relfolder, sha, ts, path)
    for mailbox in sorted(os.listdir(root)):
        mdir = os.path.join(root, mailbox)
        if not os.path.isdir(mdir):
            continue
        for dirpath, dirnames, filenames in os.walk(mdir):
            dirnames.sort()
            rel = os.path.relpath(dirpath, mdir)
            for fn in sorted(filenames, key=natural_key):
                path = os.path.join(dirpath, fn)
                with open(path, "rb") as f:
                    raw = f.read()
                if rel == ".":
                    continue  # Enron has no loose files at the mailbox top; skip any
                msgs.append((mailbox, rel, hashlib.sha256(raw).hexdigest(), date_ts(raw), path))
    return msgs


def folder_map(relfolders):
    mapping, n = {}, 0
    for rel in sorted(relfolders):
        key = rel.lower()
        if key in SPECIAL:
            mapping[rel] = SPECIAL[key]
        else:
            n += 1
            mapping[rel] = f"Folder {n:02d}"
    return mapping


def rewrap(raw, pack, boundary):
    """The message as multipart/mixed: its own body first, then the pack."""
    raw = raw.replace(b"\r\n", b"\n")
    end = raw.find(b"\n\n")
    head, body = (raw, b"") if end < 0 else (raw[:end], raw[end + 2:])
    kept, mime = [], []
    drop = False
    for line in head.split(b"\n"):
        if line[:1] in (b" ", b"\t"):
            (mime if drop else kept).append(line)
            continue
        name = line.split(b":", 1)[0].strip().lower()
        drop = name in (b"content-type", b"content-transfer-encoding", b"mime-version")
        if drop and name != b"mime-version":
            mime.append(line)
        elif not drop:
            kept.append(line)
    if not any(m.lower().startswith(b"content-type:") for m in mime):
        mime.insert(0, b"Content-Type: text/plain; charset=us-ascii")
    b = boundary.encode()
    out = kept + [b"MIME-Version: 1.0", b'Content-Type: multipart/mixed; boundary="' + b + b'"', b"",
                  b"This is a multi-part message in MIME format.", b"", b"--" + b] + mime + [b"", body.rstrip(b"\n")]
    for name, ctype, data in pack:
        enc = base64.encodebytes(data).rstrip(b"\n")
        out += [b"--" + b, f'Content-Type: {ctype}; name="{name}"'.encode(),
                f'Content-Disposition: attachment; filename="{name}"'.encode(),
                b"Content-Transfer-Encoding: base64", b"", enc]
    out += [b"--" + b + b"--", b""]
    return b"\n".join(out)


def write_maildir(base, folder, items, unread_inbox=True):
    """items: list of (raw, ts, sha). Returns [(folder, sha)] written."""
    d = base if folder == "INBOX" else os.path.join(base, "." + folder)
    for sub in ("cur", "new", "tmp"):
        os.makedirs(os.path.join(d, sub), exist_ok=True)
    if folder != "INBOX":
        open(os.path.join(d, "maildirfolder"), "wb").close()
    written = []
    for seq, (raw, ts, sha) in enumerate(items, start=1):
        mtime = ts if ts is not None else FALLBACK_MTIME
        seen = not (folder == "INBOX" and unread_inbox and int(sha[:2], 16) < 26)
        name = f"{mtime}.B{seq:07d}.bench,S={len(raw)}:2,{'S' if seen else ''}"
        path = os.path.join(d, "cur", name)
        with open(path, "wb") as f:
            f.write(raw)
        os.utime(path, (mtime, mtime))
        written.append((folder, hashlib.sha256(raw).hexdigest()))
    return written


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("src")
    ap.add_argument("out")
    ap.add_argument("--users", type=int, default=50)
    ap.add_argument("--large", type=int, default=50000)
    ap.add_argument("--attachments", type=int, default=200)
    ap.add_argument("--open-targets", type=int, default=5)
    ap.add_argument("--domain", default="example.com", help="login domain: userNN@DOMAIN")
    ap.add_argument("--source", default="enron_mail_20150507",
                    help="what SRC is, for the manifest (synthetic runs say so)")
    ap.add_argument("--source-sha256", default=None, help="SHA-256 of the source tarball, for the manifest")
    args = ap.parse_args()

    mail_out = os.path.join(args.out, "mail")
    if os.path.exists(mail_out):
        sys.exit(f"{mail_out} exists; build into an empty directory")
    os.makedirs(args.out, exist_ok=True)

    att_dir = os.path.join(args.out, "attachments")
    subprocess.run([sys.executable, "-I", os.path.join(HERE, "attachments", "make.py"), att_dir],
                   check=True, stdout=subprocess.DEVNULL)
    sys.dont_write_bytecode = True
    sys.path.insert(0, os.path.join(HERE, "attachments"))
    import make as attmake  # noqa: E402  (FILES: name, content type, maker)
    pack = []
    for name, ctype, _ in attmake.FILES:
        with open(os.path.join(att_dir, name), "rb") as f:
            pack.append((name, ctype, f.read()))

    print("scanning", args.src, file=sys.stderr)
    msgs = scan(args.src)
    counts = {}
    for m in msgs:
        counts[m[0]] = counts.get(m[0], 0) + 1
    ranked = sorted(counts, key=lambda mb: (-counts[mb], hashlib.sha256(mb.encode()).hexdigest()))
    if len(ranked) < args.users:
        sys.exit(f"only {len(ranked)} mailboxes in {args.src}, need {args.users}")
    chosen = ranked[: args.users]
    user_of = {mb: f"user{i:02d}" for i, mb in enumerate(chosen, start=1)}

    by_user = {u: [] for u in user_of.values()}
    for m in msgs:
        if m[0] in user_of:
            by_user[user_of[m[0]]].append(m)

    # Large: from every mailbox but user01's own.
    src01 = chosen[0]
    pool, seen_sha = [], set()
    for m in sorted((m for m in msgs if m[0] != src01), key=lambda m: (m[3] if m[3] is not None else NO_DATE, m[2])):
        if m[2] in seen_sha:
            continue
        seen_sha.add(m[2])
        pool.append(m)
        if len(pool) == args.large:
            break
    if len(pool) < args.large:
        sys.exit(f"only {len(pool)} messages available for Large, need {args.large} (use --large)")

    manifest_users, manifest_msgs, targets = [], [], []
    for user in sorted(by_user):
        own = by_user[user]
        fmap = folder_map({m[1] for m in own})
        folders = {}
        for m in own:
            folders.setdefault(fmap[m[1]], []).append(m)
        carriers, target_shas = set(), []
        if user == "user01":
            inbox = sorted(folders.get("INBOX", []), key=lambda m: (-(m[3] or 0), m[2]))
            target_shas = [m[2] for m in inbox[: args.open_targets]]
            rest = sorted((m for m in own if m[2] not in target_shas), key=lambda m: m[2])
            carriers = set(target_shas) | {m[2] for m in rest[: max(0, args.attachments - len(target_shas))]}
        base = os.path.join(mail_out, user, "Maildir")
        counts_out = {}
        written = []
        for folder in sorted(folders):
            items = []
            # Oldest first, so UIDs follow the date.
            for m in sorted(folders[folder], key=lambda m: (m[3] if m[3] is not None else NO_DATE, m[2])):
                with open(m[4], "rb") as f:
                    raw = f.read()
                if m[2] in carriers:
                    raw = rewrap(raw, pack, "bench-" + m[2][:24])
                    if m[2] in target_shas:
                        targets.append({"user": user, "folder": folder, "order": target_shas.index(m[2]),
                                        "message_id": header(raw, "Message-ID"),
                                        "sha256": hashlib.sha256(raw).hexdigest()})
                items.append((raw, m[3], m[2]))
            written += write_maildir(base, folder, items)
            counts_out[folder] = len(items)
        if user == "user01":
            items = []
            for m in pool:
                with open(m[4], "rb") as f:
                    items.append((f.read(), m[3], m[2]))
            written += write_maildir(base, "Large", items)
            counts_out["Large"] = len(items)
        for folder, sha in written:
            manifest_msgs.append([user, folder, sha])
        manifest_users.append({"user": user, "login": f"{user}@{args.domain}", "messages": len(written),
                               "folders": dict(sorted(counts_out.items()))})
        print(f"{user}: {len(written)} messages in {len(counts_out)} folders", file=sys.stderr)

    targets.sort(key=lambda t: t["order"])
    manifest = {
        "schema": SCHEMA,
        "source": {"name": args.source, "sha256": args.source_sha256},
        "rule": __doc__.split("Selection rule (design §5):", 1)[1].split("No real names", 1)[0].strip(),
        "params": {"users": args.users, "large": args.large, "attachments": args.attachments,
                   "open_targets": args.open_targets, "domain": args.domain},
        "attachment_pack": [{"name": n, "content_type": c, "sha256": hashlib.sha256(d).hexdigest(), "size": len(d)}
                            for n, c, d in pack],
        "users": manifest_users,
        "total_messages": len(manifest_msgs),
        "open_targets": targets,
        "messages": sorted(manifest_msgs),
    }
    path = os.path.join(args.out, "manifest.json")
    data = json.dumps(manifest, indent=1, sort_keys=False).encode() + b"\n"
    with open(path, "wb") as f:
        f.write(data)
    digest = hashlib.sha256(data).hexdigest()
    with open(os.path.join(args.out, "manifest.sha256"), "w") as f:
        f.write(f"{digest}  manifest.json\n")
    print(f"manifest {digest} ({len(manifest_msgs)} messages)")


if __name__ == "__main__":
    main()
