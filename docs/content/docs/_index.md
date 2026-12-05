---
title: Overview
weight: 1
bookFlatSection: false
movedAnchors:
  documentation: "docs/"
---

Everything needed to drive the DFRobot M0601 hub motor with this repo, whether you're
calling the library from Rust or running the CLI against a motor on the bench.

If you've landed here from a search engine, the [front page](../_index.md) is
the orientation — it has the three facts that explain almost everything about this
motor, and it points at the right track for what you're doing.

## The sections

- **[Getting started](getting-started.md)** — build, install, wire, and
  get serial-port permissions right.
- **[First-spin tutorial](tutorial.md)** — bare wires to a spinning
  wheel, narrated step by step.
- **[Safety](safety.md)** — what brakes, what coasts, and what will hurt
  you. Short; read it before the wheel is on the ground.
- **[CLI guide](cli/_index.md)** — a detailed page per subcommand.
- **[Library guide](library/_index.md)** — calling `m0601` from Rust.
- **[Sample code](samples/_index.md)** — the runnable code in this repo:
  `four_wheel_minimal.rs` and the `m0601-quad` rover app.
- **[Concepts](concepts/_index.md)** — the design notes: why the driver behaves
  the way it does.
- **[Protocol reference](protocol.md)** — the wire format, byte by byte,
  with sourcing.
- **[FAQ](faq.md)** and
  **[Troubleshooting](troubleshooting.md)** — when something's off.
- **[Internals](internals.md)** — how the crate is built, for
  contributors.
