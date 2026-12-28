---
title: Documentation
editLink: true
---

# Documentation

New here? [Getting started](getting-started.md) installs the tools and translates a small sample app. [What works](coverage.md) says what the generators translate today, and what answers 501.

## Connect

For a PHP app that works with a Rust or Go service.

- [Bridge](bridge.md): PHP packages from Rust and Go, PHP's login and session, tenants, security and the protocol.
- [Three-way bridge](bridge-peers.md): the design for PHP, Rust and Go in one app. The Go package host is built; the rest is a plan.
- [Connector](connector.md): one signed routing table in front of every app. In progress.

## Convert

In the order you use them.

- [Facts](php-facts.md): the types, routes and models read from the PHP app.
- [Auditor](audit.md): what needs care, and how each Composer package maps.
- [Generator](generate.md): every translation rule, the report, decisions and limits. Most rules apply to both targets.
- [Go target](go.md): how to use it, what differs in the Go output, and what is missing.
- [Differential testing](diff.md): record requests, replay them on PHP and on the generated app, and compare.

## Reference

- [Compatibility kit](compat.md): what PHP, Rust and Go can share, such as encryption, cookies, password hashes and sessions.
