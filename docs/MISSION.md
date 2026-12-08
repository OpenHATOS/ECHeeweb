# ECHeeweb: Mission, Vision and Purpose

This document records why ECHeeweb exists, who it is for, and the principles
that guide design decisions. It is written for both human contributors and
AI agents. When a design choice is unclear, use this document to decide.
If a change would conflict with it, raise the conflict; do not work around it.

## Mission

Give people a free, open, private and secure web browser that they can
inspect, and give website developers and test engineers the tools they need
to build, check and automate the web, without a private protocol or a hidden
data business.

## Vision

A web browser that protects its user by default and does not need to be
trusted on faith. Its code is written in Rust and can be read. Its privacy
and security settings are visible. Developers use the same browser to inspect
their sites, and test and CI/CD engineers use it for automated tests, with
open standards.

## What ECHeeweb is

ECHeeweb is a web browser. It contains:

- **Privacy and security by default:** the browser blocks tracking, makes no
  network request that the user or the loaded page did not cause, and keeps
  each optional feature in a setting that the user can see.
- **Developer tools in the user interface:** tools to inspect pages, the
  network, storage and scripts, for website developers.
- **Automation:** an optional API server, an optional MCP server, a headless
  mode for CI/CD, and compatibility with Playwright.
- **Optional Zorva integration:** when ECHeeweb runs on the same system as
  Zorva, it can use extra functions. ECHeeweb never requires Zorva.

## Platforms

HATOS is the first-class platform. ECHeeweb is designed first for modern
x86-64 desktop hardware that runs HATOS. Linux, Windows and macOS are also
supported.

## Who it is for

Draft order of priority:

1. People who want a private and secure daily browser.
2. Website developers who need to inspect and debug their sites.
3. Test and CI/CD engineers who automate browser tests.

## Guiding principles

These are listed in draft priority order.

### 1. Private and secure by default

The default settings protect the user. A feature that weakens privacy or
security is off by default, and the user can turn it on in a setting that
describes its effect.

- No telemetry, crash reporting or update check is on by default.
- Each network connection is caused by the user or by the loaded page.

### 2. Pure Rust and inspectable

The browser is written in Rust. Native (non-Rust) code in the shipped
binaries is an exception. Each exception is listed in a register, has a
tracking issue, and has a planned replacement where one exists.

### 3. Works alone

ECHeeweb works without Zorva. Zorva integration is optional, detected at run
time, local only, and visible to the user.

### 4. Powerful for developers without weakening the default user

Developer tools and automation give developers full power. They do not change
the security of the default browsing profile. Automation starts only when the
user turns it on.

### 5. Open standards for automation

Automation uses open standards, such as WebDriver BiDi and a subset of the
Chrome DevTools Protocol. ECHeeweb does not use a private automation protocol.

### 6. HATOS first, and works on Linux, Windows and macOS

Each feature must work on HATOS first. Each feature must also work on the
other supported platforms, unless a documented platform limit applies.

## Sustainability model

<!-- Maintainer review needed -->

ECHeeweb is open source. It does not have paid-only features. The project
does not reserve a security or privacy feature for a paid edition.

## Non-goals

- **A Chromium or Firefox fork.** ECHeeweb is a new browser. It reuses parts
  of the web platform as Rust crates.
- **An advertising or data business model.** ECHeeweb does not sell data and
  does not show advertising.
- **Hidden automation or remote control.** Automation and remote control
  start only with a visible, explicit setting.
- **Features that need a hosted service.** Core browser features work without
  an account and without a service that ECHeeweb runs.

## How to use this document

- **Contributors and agents:** before you propose or build a feature, check
  it against the guiding principles. Say in the pull request which principle
  a design trade-off favours.
- **Conflicts:** if a request or a task appears to conflict with this
  document, stop and ask the maintainers. Do not silently pick one side.
- **Changes:** this document changes only by deliberate decision of the
  maintainers, through a reviewed pull request.
