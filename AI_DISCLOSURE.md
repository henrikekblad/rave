# AI disclosure

Rave is developed with heavy use of AI coding agents. This file says how, so you can judge the
project with that in mind.

## Who does what

Rave has one maintainer, Henrik Ekblad, a developer for over 25 years who also uses AI agents in
his day job. He decides what Rave should do and how it should behave, and uses it every day for
his own mail, calendar, chat and files. Most of the code,
tests and documentation since the fork from [Rav](https://github.com/naust-mail/rav) in
December 2026 is written by AI agents (Anthropic's Claude, through Claude Code) working
under his direction.

The code inherited from Rav and oxi, and pull requests from other contributors, are their
authors' own work; this declaration covers what is added in this repository. Counted line by
line with `git blame` (following moved and copied lines) in December 2026, about 9 % of
today's code is still the inherited code, about 4 % comes from other contributors (including
fixes taken from other Rav forks), and about 87 % was added in Rave.

## By area

| Area | AI involvement | In practice |
|---|---|---|
| Design | Pair | The maintainer sets the goals and makes the decisions; agents research options, write design notes and propose trade-offs, which are accepted, changed or turned down. |
| Implementation | Generated | Agents write the code from those decisions. The maintainer reviews the changes that matter most (sign-in, permissions, anything that touches mail or stored data), and every change is checked by tests, a separate AI review and his own daily use before a release. |
| Testing | Generated | Agents write the automated tests (Rust and frontend, over 9,000 in all). The maintainer tests by hand in daily use, on his own installation, and on test installs before releases. |
| Documentation | Generated | Agents write the docs and changelog; the maintainer reviews what users read first (README, install guides, release notes). |
| Review | Assisted | Every change runs the full test suite, clippy and type checks, and new code gets a separate AI review for bugs and security that did not write it; the maintainer goes through the findings before it is merged. Security findings and their fixes are listed in the changelog. Contributors' pull requests are reviewed the same way and by the maintainer. |
| Deployment | Assisted | Release, packaging and install scripts are agent-written. Releases, tags, store uploads and anything published are done or approved by the maintainer. |

Levels: *Hint* (AI suggested), *Assisted* (a person did the work with AI help), *Pair* (shared),
*Generated* (AI did the work under a person's direction).

## What this means for you

- Rave is not "vibe-coded" in the sense of unreviewed output: changes go through tests, review
  and daily use before a release. Not every line has been read by a person, so outside review is
  especially welcome: security reports are handled by the maintainer, see [SECURITY.md](SECURITY.md).
- Questions about how something was made are welcome in
  [Discussions](https://github.com/henrikekblad/rave/discussions).

*Last updated: 2026-12-28.*
