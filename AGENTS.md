# Guidance for AI agents and contributors

Read [docs/MISSION.md](docs/MISSION.md) before you start work. It defines
the purpose of ECHeeweb, who it is for, and the principles that design
decisions must follow.

## Rules that are easy to break by accident

1. **Pure Rust.** Do not add a dependency that builds C, C++ or assembly
   from source, links a system library other than an OS-level one, or uses
   `cc`, `cmake`, `bindgen`, `pkg-config` or a similar build tool. Do not
   write `extern` FFI in our own crates, and do not start other programs
   (`std::process::Command`) from shipped code. The scope is **only what
   ships**: the browser binaries and their runtime dependency graph, on every
   supported platform. Build tooling (`xtask`, build scripts and
   build-dependencies), tests and dev-dependencies are out of scope. They may
   start processes. If they compile native code, they are listed in the
   register as `tooling`, with no tracking issue.
   - **Allowed without an issue (`platform-api`):** the kernel and libc
     (through `libc` or `rustix`); Windows system DLLs and the import
     libraries that ship inside the `windows-*` crates; macOS system
     frameworks and libSystem; on Linux, the Wayland and X11 client libraries
     and the Vulkan and GL loaders, loaded at run time. These are present on
     every desktop install and have no realistic replacement. They are listed
     in the register so that they are visible.
   - **Allowed only with an exception and an issue:** bindings to non-OS
     native libraries (for example SpiderMonkey, V8, FreeType, fontconfig,
     libxkbcommon, GTK, D-Bus client libraries, codec libraries), and any C,
     C++ or assembly code.
   - **Adding a native dependency:** add the register entry, open a
     `native-exception` issue with the issue form, put the issue URL in the
     entry, and run `cargo xtask native-report`. Do all of this in the same
     commit. CI enforces the rule with `cargo xtask native-check`, but CI does
     not catch every case, so the rule applies to all native code.
2. **Private by default.** Do not add telemetry, crash reporting or update
   checks that are on by default. The browser makes no network request that
   the user or the loaded page did not cause. Each optional network feature
   is a user-visible setting.
3. **Automation is off by default.** The API server, the MCP server and the
   automation protocol endpoints start only on an explicit flag or setting.
   They bind to loopback by default and require a token or a socket
   permission. Headless mode does not turn them on silently.
4. **Zorva is optional.** No feature may require Zorva. The integration is
   detected at run time, works only on the local system, and the user can see
   it and disable it.
5. **License.** All code is MIT OR Apache-2.0. Check each new dependency
   against `deny.toml` before you add it.
6. **HATOS is the first-class platform.** A feature must work on HATOS
   (x86-64 desktop) first. Do not add a dependency that cannot build for
   `x86_64-unknown-linux-musl`, and do not assume a GPU. Rendering on the CPU
   is the baseline.

If a task conflicts with these rules or with docs/MISSION.md, stop and ask.

## Repository layout

This repository is one Cargo workspace with these parts:

| Path | Contents | License |
|------|----------|---------|
| `crates/` | Rust crates of the browser, in one workspace (`crates/*`) | MIT OR Apache-2.0 |
| `xtask/` | Build and check tasks, such as `cargo xtask native-check` and `cargo xtask native-report`. Tooling, not shipped | MIT OR Apache-2.0 |
| `web/` | Static documentation website for users and developers, made with Astro Starlight from Markdown | Content (`web/src/content/`): CC BY 4.0. Site code: MIT |
| `docs/` | Project documents that stay in this repository (see below), and the document templates | MIT OR Apache-2.0 |
| `native-exceptions.toml` | Register of native (non-Rust) code in the shipped binaries. It is the source of truth for the native-code check | MIT OR Apache-2.0 |

- The root `Cargo.toml` is the only workspace. Each crate in `crates/`
  inherits the workspace lints. `#![forbid(unsafe_code)]` is set by the
  workspace lints unless a crate has an entry in the register.
- `docs/` holds the project documents that stay in this repository. It is not
  the documentation website.

## Keep the documentation current

For each code change, find out if the documentation must change too. Do
this before you report the task as complete.

1. **Website (`web/`).** This is the user and developer documentation.
   If the change has an effect on what a user or a developer sees or
   does (install, configure, command-line flags, settings, screens, error
   messages, behavior), update the pages in `web/` in the same commit or
   pull request as the code.
2. **Wiki.** If the change has an effect on a PRD, RFC, ADR, research page
   or other wiki page, change the wiki. Examples: a design changes during
   implementation, an RFC becomes `implemented`, or a requirement changes.
   - Do not change the wiki before the code change merges. The wiki has
     only one version, and it must agree with `main`.
   - In the pull request body, add a section with the heading
     `## Wiki changes`. List each page to change and the change to make.
     If no wiki change is necessary, write "None".
   - Right after the pull request merges, apply the listed changes to the
     wiki, then add a comment to the pull request with links to the
     changed pages.
   - New proposals (a new PRD, RFC or ADR with the status `draft` or
     `proposed`) are not code changes. You can add them to the wiki at any
     time.
3. If neither the website nor the wiki must change, say so in the pull
   request body or the commit message.

While the temporary git workflow is in effect (see the end of this file),
there are no pull requests. Put the `Wiki changes` list in the commit
message, and apply the wiki changes right after you push the commit to
`main`.

## Security-sensitive code

Review this code with extra care, and say in the pull request which
security property the change affects:

- Sandboxing and process isolation of web content.
- TLS and certificate validation. TLS uses `rustls` with the pure-Rust
  `rustls-rustcrypto` provider. Do not turn off certificate checks, even for
  tests in shipped code.
- The automation endpoints (API server, MCP server, automation protocol).
  Check the loopback binding, the token and the socket permission.
- Storage of cookies, saved credentials and other secrets.
- The update path, if and when it exists.

## Design documents live in the wiki

Keep product and design documents in the GitHub wiki
(<https://github.com/OpenHATOS/ECHeeweb/wiki>), not in this code repository.
This includes:

- PRDs (product requirements)
- ADRs (architecture decision records)
- RFCs (design proposals)
- Research reports and reference summaries
- Roadmaps, plans and other planning notes

The wiki is a separate git repository with one `master` branch. Every
branch and worktree of the code sees the same, latest version of each
document, and the code history stays free of planning churn.

Only these documents stay in this repository: `README.md`, `AGENTS.md`,
`CLAUDE.md`, `docs/MISSION.md`, the document templates in
`docs/templates/`, the license files (`LICENSE-MIT`, `LICENSE-APACHE`), the
policy files such as `native-exceptions.toml`, the user and developer
documentation website in `web/`, and documentation that must change
together with the code (API references, code comments, docstrings).

### How to edit the wiki

1. Clone it outside this repository's working tree, for example into a
   scratch directory:
   `git clone https://github.com/OpenHATOS/ECHeeweb.wiki.git`
2. Add or change the Markdown pages, commit, and push to `master`. Before
   you push, pull and rebase, because other agents and branches write to
   the same wiki.
3. Do not add the wiki as a submodule, and do not copy wiki pages into this
   repository.

### Wiki conventions

Follow the conventions of the `OpenHATOS/mdm` and `OpenHATOS/EEP` wikis:

- **Page names** use hyphens for spaces. The page name becomes the URL, for
  example `RFC-0002-Check-Packs-Security-Baselines.md`.
- **Numbered documents** use a type prefix and a four-digit number:
  `PRD-0001-...`, `ADR-0001-...`, `RFC-0001-...`. Use the next free number
  for that type. Never reuse or change a number.
- **Templates:** make each PRD, RFC and ADR from its template in
  `docs/templates/` (`PRD-Template.md`, `RFC-Template.md`,
  `ADR-Template.md`). Keep every section of the template. If a section
  does not apply, keep the heading and say why. The PRD and RFC templates
  start with a header list that gives the status and the related links.
  The ADR template uses a list of the MADR metadata fields (see below).
- **Reference material:** put summary pages for external sources under a
  `Ref-` prefix, and store source files (such as PDFs) in a subfolder, for
  example `compliance/pdfs/`.
- **Index pages for numbered documents:** each numbered type has one
  index page: `PRD-Index.md`, `ADR-Index.md` and `RFC-Index.md`. The index
  lists every document of that type, in number order, with its status and
  a one-line summary. When you add a numbered document or change its
  status, update its index page. Do not list individual PRDs, ADRs or RFCs
  in `Home.md` or `_Sidebar.md`; those pages link only to the three index
  pages.
- **Navigation for other pages:** when you add any other page, add a link
  with a one-line description to `Home.md`, and add the page to
  `_Sidebar.md` under the correct heading.
- **Links:** link wiki pages by page name without `.md`, for example
  `[RFC-0001](RFC-0001-Example-Title)`. From code, issues and pull
  requests, link with the full wiki URL.

### ADRs use MADR

Write architecture decision records in the
[MADR](https://adr.github.io/madr/) format (Markdown Architectural Decision
Records, version 4). Always use the full template. A copy of it, with
only the change to the metadata given below, is in
`docs/templates/ADR-Template.md` (source:
<https://github.com/adr/madr/blob/4.0.0/template/adr-template.md>). Do not
use the minimal or bare templates.

- Include every section of the full template, in its order: Context and
  Problem Statement, Decision Drivers, Considered Options, Decision
  Outcome (with Consequences and Confirmation), Pros and Cons of the
  Options, More Information. Do not remove the sections that MADR marks
  as optional. If a section does not apply, keep it and say why.
- Keep the MADR metadata fields: status, date, decision-makers,
  consulted and informed. Write them as a list under the title, as in
  `docs/templates/ADR-Template.md`. Do not use YAML front matter.
- Use the MADR status values: `proposed`, `accepted`, `rejected`,
  `deprecated`, or `superseded by ADR-NNNN`. When an ADR is superseded,
  update the status of the old ADR and link the new one. Do not delete
  or rewrite an accepted ADR; write a new ADR that supersedes it.
- Add links to the related issues, RFCs and PRDs in More Information.

Deviations from MADR for this project:

- **Location:** ADRs go in the wiki, not in `docs/decisions/` in this
  repository.
- **File name:** MADR uses `NNNN-title-with-dashes.md`. The wiki is one
  flat folder that holds all document types, so add the type prefix and
  use title case like the other wiki pages: `ADR-0001-Title-With-Dashes.md`.
- **Metadata:** MADR puts the metadata in YAML front matter. The GitHub
  wiki does not hide front matter. It shows the fields as one large
  heading. Thus, ADRs write the same fields as a list under the title.
- **Index:** MADR does not define an index. List each ADR on
  `ADR-Index.md`, as described in the wiki conventions above.

### Writing rules for wiki documents

Each wiki document uses three writing standards. Each standard has its own
area of use.

1. **Requirement keywords: BCP 14
   ([RFC 2119](https://www.rfc-editor.org/rfc/rfc2119) and
   [RFC 8174](https://www.rfc-editor.org/rfc/rfc8174)).**
   - Use the keywords MUST, MUST NOT, REQUIRED, SHALL, SHALL NOT, SHOULD,
     SHOULD NOT, RECOMMENDED, NOT RECOMMENDED, MAY and OPTIONAL only in
     capitals, and only with the BCP 14 meaning.
   - Do not write these words in capitals for other meanings.
   - Each PRD and RFC includes the BCP 14 boilerplate paragraph from its
     template.
2. **Requirement syntax: EARS (Easy Approach to Requirements Syntax).**
   - Write each requirement in a PRD or RFC as one EARS statement that
     contains one BCP 14 keyword.
   - For a mandatory requirement, use SHALL or SHALL NOT, as EARS does. Do
     not use MUST or MUST NOT in requirement statements. Use SHOULD, SHOULD
     NOT or MAY for requirements that are not mandatory.
   - The PRD template lists the EARS patterns.
   - Give each requirement an identifier that does not change, for example
     `PRD-0001-R2` or `RFC-0007-R5`.
3. **All other text: ASD-STE100 Simplified Technical English.**
   - Write all other wiki text in ASD-STE100 (Issue 9). This includes
     descriptions, procedures, research reports, ADRs, and the prose
     sections of PRDs and RFCs.
   - The exceptions are requirement statements (rules 1 and 2), quoted
     text, titles of cited documents, code, identifiers, and command
     output.
   - If you have the `asd-ste100` skill, use it to write and check the
     text.
   - The most important STE rules are:
     - Use only approved words, with their approved meaning. For example,
       "make sure", not "ensure", and "use", not "utilize".
     - You can use technical nouns and technical verbs of the subject
       field, for example `browser`, `policy`, `enrol` and `deploy`. Use
       one name for one item.
     - Use the active voice and simple verb tenses. Do not use "-ing"
       forms.
     - Write descriptive sentences of no more than 25 words, and
       procedural sentences of no more than 20 words. Write one
       instruction in each step.
     - Do not use semicolons, contractions or Latin abbreviations (write
       "for example", not "e.g.").

The wiki does not exist until its first page is created in the GitHub web
interface. If the clone fails with "Repository not found", ask a maintainer
to create the Home page first.

## Git workflow (temporary)

During early development, work and commit directly on `main`. Do not create
feature branches. This rule will be removed when the project moves to a
branch and pull request workflow.
