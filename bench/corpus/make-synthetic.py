#!/usr/bin/env python3
"""Make a small fake mail tree shaped like the CMU Enron release, for
developing the harness without the real corpus.

The layout is the same as enron_mail_20150507's `maildir/`:

  OUT/maildir/<mailbox>/<folder>[/<subfolder>]/<n>.

with one RFC 822 message per file (LF line ends, Enron's X-From/X-To/X-Folder
headers). Mailbox sizes follow a long tail, as in Enron, so build.py's "the
largest mailboxes" rule has something to choose from. Names, addresses and
text are generic (alice-a, example.com) and the output is the same for the
same arguments.

Usage: make-synthetic.py OUT [--mailboxes 60] [--messages 20000] [--seed 71]
"""
import argparse
import datetime as dt
import os
import random

FIRST = ["alice", "bob", "carol", "dave", "erin", "frank", "grace", "heidi", "ivan", "judy", "mallory",
         "niaj", "olivia", "peggy", "rupert", "sybil", "trent", "victor", "walter", "wendy"]
LAST = ["adams", "brown", "clark", "davis", "evans", "fisher", "green", "hall", "irwin", "jones",
        "king", "lewis"]
FOLDERS = ["inbox", "sent_items", "_sent_mail", "deleted_items", "all_documents", "discussion_threads",
           "notes_inbox", "calendar", "projects/alpha", "projects/beta", "contracts", "personal"]
WORDS = ("the of and to in for on with by at from about pipeline gas power capacity contract trading "
         "desk risk limit schedule delivery settlement meeting forecast volume price storage plan "
         "review quarterly report team station compressor western northern line flows week month "
         "please read attached figures questions update draft final agreement counterparty credit "
         "invoice approval budget project status deadline weather demand supply market position "
         "regulatory filing tariff transport hub basis spread option hedge portfolio").split()
RARE = ["zephyrine", "quillwort", "obsidianite", "marmalade", "kittiwake"]


def message(rng, n, sender, recipients, date, folder, mailbox):
    subject = " ".join(rng.choice(WORDS) for _ in range(rng.randint(2, 6))).capitalize()
    if rng.random() < 0.2:
        subject = "RE: " + subject
    paras = []
    for _ in range(rng.randint(1, 6)):
        words = [rng.choice(WORDS) for _ in range(rng.randint(15, 80))]
        if rng.random() < 0.01:
            words.insert(rng.randrange(len(words)), rng.choice(RARE))
        paras.append(" ".join(words).capitalize() + ".")
    body = "\n\n".join(paras)
    # Wrap at 72 like the Notes/Outlook exports in Enron.
    lines = []
    for para in body.split("\n"):
        line = ""
        for w in para.split():
            if len(line) + len(w) + 1 > 72:
                lines.append(line)
                line = w
            else:
                line = f"{line} {w}" if line else w
        lines.append(line)
    to = ", ".join(f"{r[0]}.{r[1]}@example.com" for r in recipients)
    xto = ", ".join(f"{r[0].capitalize()} {r[1].capitalize()}" for r in recipients)
    stamp = date.strftime("%a, %d %b %Y %H:%M:%S -0800 (PST)")
    return (
        f"Message-ID: <{n}.{1075840000000 + n}.JavaMail.bench@example>\n"
        f"Date: {stamp}\n"
        f"From: {sender[0]}.{sender[1]}@example.com\n"
        f"To: {to}\n"
        f"Subject: {subject}\n"
        "Mime-Version: 1.0\n"
        "Content-Type: text/plain; charset=us-ascii\n"
        "Content-Transfer-Encoding: 7bit\n"
        f"X-From: {sender[0].capitalize()} {sender[1].capitalize()}\n"
        f"X-To: {xto}\n"
        "X-cc: \n"
        "X-bcc: \n"
        f"X-Folder: \\{mailbox}\\{folder}\n"
        f"X-Origin: {mailbox.upper()}\n"
        f"X-FileName: {mailbox}.nsf\n"
        "\n" + "\n".join(lines) + "\n"
    ).encode("ascii")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out")
    ap.add_argument("--mailboxes", type=int, default=60)
    ap.add_argument("--messages", type=int, default=20000)
    ap.add_argument("--seed", type=int, default=71)
    args = ap.parse_args()
    rng = random.Random(args.seed)

    people = [(f, l) for l in LAST for f in FIRST]
    rng.shuffle(people)
    boxes = people[: args.mailboxes]
    # Long tail: mailbox i gets a share proportional to 1/(i+1).
    weights = [1 / (i + 1) for i in range(len(boxes))]
    total_w = sum(weights)
    sizes = [max(5, int(args.messages * w / total_w)) for w in weights]
    start = dt.datetime(1999, 1, 1)
    span = (dt.datetime(2002, 6, 30) - start).total_seconds()

    n = 0
    root = os.path.join(args.out, "maildir")
    for (first, last), size in zip(boxes, sizes):
        mailbox = f"{last}-{first[0]}"
        used = FOLDERS[: rng.randint(4, len(FOLDERS))]
        counters = {}
        for _ in range(size):
            n += 1
            folder = rng.choices(used, weights=[6 if f == "inbox" else 3 if "sent" in f else 1 for f in used])[0]
            sender = (first, last) if "sent" in folder else rng.choice(people)
            recipients = [rng.choice(people) for _ in range(rng.randint(1, 3))]
            if "sent" not in folder:
                recipients[0] = (first, last)
            date = start + dt.timedelta(seconds=rng.random() * span)
            date = date.replace(microsecond=0)
            counters[folder] = counters.get(folder, 0) + 1
            d = os.path.join(root, mailbox, folder)
            os.makedirs(d, exist_ok=True)
            with open(os.path.join(d, f"{counters[folder]}."), "wb") as f:
                f.write(message(rng, n, sender, recipients, date, folder, mailbox))
    print(f"{n} messages in {len(boxes)} mailboxes under {root}")


if __name__ == "__main__":
    main()
