---
title: Concepts
weight: 70
bookCollapseSection: true
movedAnchors:
  concepts--design-notes: "docs/concepts/"
---

The CLI and library pages tell you *what* to do. This section is the *why* — the
handful of hardware and protocol facts that shaped every interesting decision in the
driver. None of it is required reading to spin a wheel, but it's what turns "the docs
said to do this" into "of course it works this way."

Each page stands alone, but they build on each other roughly in this order:

- **[Polling and the fail-safe](polling-and-failsafe.md)** — why the
  motor coasts when you stop talking to it, and why that's the feature, not the bug.
- **[The bus](the-bus.md)** — half-duplex RS485, addressing, and the
  frame spacing that keeps a periodic drive loop from corrupting itself.
- **[Telemetry and echo](telemetry-and-echo.md)** — the two reply
  layouts, adapter echoes, and a genuinely dangerous frame-alignment bug the driver
  is built to avoid.
- **[Stopping safely](stopping-safely.md)** — why a stop starts by
  switching modes, and how a whole vehicle stops without yawing.
- **[Latency](latency.md)** — the FTDI 16 ms timer that quietly breaks
  short reply windows, and the two ways the driver defeats it.
- **[Setpoint shaping](setpoint-shaping.md)** — the motor's own ramps,
  the host-side `SlewLimiter`, and why a fail-safe must never ramp.
- **[Where the driver ends](driver-boundary.md)** — what this crate owns
  (the wire, the bus, one motor) versus what it deliberately leaves to your robot, and
  the seams for reaching past the defaults.

If you only read one, read the bus and echo pages — together they explain most of
what looks like superstition in the multi-motor code.
