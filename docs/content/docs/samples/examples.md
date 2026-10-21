---
title: Crate examples
weight: 1
---

# Crate examples

Three files. Two are meant to be read and run — the same four-wheel loop over one
shared bus and over a bus per wheel; the third exists only to be compiled.

## `four_wheel_minimal.rs` — the driver on one screen

```sh
cargo run -p m0601 --example four_wheel_minimal -- /dev/ttyUSB0
```

Four motors at IDs 1–4 on one RS485 adapter. About 50 lines of actual code, and it
touches every part of the multi-motor API in the order you'd meet them:

1. **One shared bus.** `Bus::open(&port, Duration::from_millis(150))?.with_min_gap(…)`
   — the generous timeout is a backstop for the open; the loop passes its own short
   reply wait per poll. The idle gap is tightened to 2 ms so the cycle in step 5
   fits.
2. **One handle per wheel, sign convention applied once.** A `const WHEELS: [(u8,
   bool); 4]` table pairs each RS485 id with whether that corner is a mirror-image
   build, and `bus.motor(id)?.mirrored(mirror)` bakes it in at construction. After
   that line the application never touches a sign again — `+60` means forward on all
   four. ([Mirroring]({{< relref "../library/multi-motor" >}}).)
3. **A stop guard armed *before* the first frame.** `m0601::StopGuard` — built here as
   `Fleet::new().with_bus(bus.clone(), ids.clone()).stop_guard()` — whose `Drop` calls
   `safe_stop_all`. Because `Bus` is `Clone` the guard holds its own handle to the same
   port, and because it's armed before anything moves, a `?` early-return or a panic
   anywhere below still lands on a bus-wide stop.
4. **A group mode switch.** `bus.set_mode_all(&ids, Mode::Velocity)?`.
5. **The loop, budgeted before it moves.** A startup `assert!` on
   `bus_period(4, 1, bus.min_gap(), REPLY_WAIT)` — ~17.2 ms at the 2 ms gap and 2 ms
   reply wait — checks the traffic fits inside the 20 ms cycle and that the cycle
   stays at or under `drive_floor()`. Then: drive all four at 60 RPM, resend every
   ~20 ms (the [50 Hz floor]({{< relref "../concepts/polling-and-failsafe" >}})), and
   poll **one** wheel per cycle round-robin — never substituting a query for a drive
   frame, and never polling all four in one cycle. That is the
   [bus budget]({{< relref "../library/budgeting" >}}) advice as working code, right
   down to the assertion that page recommends.

This is the distilled essence of [`m0601-quad`]({{< relref "quad" >}}) with the TUI,
the logger, and the safety state machine removed, so the driver API is the only thing
on screen.

**It is safe to build without hardware.** With no port argument it prints

```
usage: four_wheel_minimal <serial-port>   e.g. /dev/ttyUSB0
```

and returns `Ok(())`, so `cargo build --examples` — and CI's
`cargo build --workspace --all-targets` — never needs a motor.

> [!CAUTION]
> With a port argument it *does* spin four wheels at 60 RPM for one second. Clear
> them first.

## `four_wheel_one_per_bus.rs` — the same loop, one adapter per wheel

```sh
cargo run -p m0601 --example four_wheel_one_per_bus -- /dev/ttyUSB0 /dev/ttyUSB1 /dev/ttyUSB2 /dev/ttyUSB3
```

The same four wheels and the same drive → poll → stop cycle, but each wheel on its own
RS485 adapter (ports in FL, FR, RL, RR order). Read it against `four_wheel_minimal` —
the differences are the point:

1. **One `Bus::open` per port, one handle per bus.** The idle gap is left at its
   default: nothing else shares the wire, so there is no budget to squeeze. Every
   wheel's id is `1` — with one motor per adapter an id only has to be unique on its
   own bus, so the factory default works and commissioning needs no `set_id` step.
2. **A `Fleet` in place of the shared bus.** `fleet.push(bus, [id])` as each port
   opens. `fleet.stop_guard()` is the same `StopGuard` as above over the whole fleet;
   its `Drop` calls `fleet.safe_stop_all()`, which runs every bus's stop sequence *at
   the same time* —
   four buses stop in the same ~300 ms as one, in step. Stopping them in turn would be
   the one-at-a-time yaw bug from [Group stops]({{< relref "../library/multi-motor#group-stops" >}}),
   just per bus instead of per wheel. `fleet.set_mode_all(Mode::Velocity)?` is the
   concurrent mode switch.
3. **A per-bus budget, and a thread per bus.** The assertion becomes
   `bus_period(1, 1, bus.min_gap(), REPLY_WAIT)` on each bus — one drive plus one
   poll, ~12.6 ms at the default 2.5 ms gap and a 5 ms reply wait, inside the 20 ms
   cycle. Then each wheel runs its own drive → poll → sleep loop on its own thread, so
   every wheel is polled every cycle — the shared-bus example can afford one poll per
   cycle round-robin. The thread per bus is the point, not decoration: a serial
   exchange is wall-clock time (the reply wait is a sleep), so doing the four
   exchanges in turn on one thread would take ~37 ms against a 20 ms cycle and every
   wheel would coast. Four buses only pay off if they are *used* in parallel. The
   threads share one `AtomicBool`: the first wheel to fail raises it, the other three
   see it within a cycle and leave their loops, and the scope joins all four before
   `main` continues — so one wheel's error reaches the stop guard with every loop
   already exited, not with three corners still driving against a coasting fourth.

> [!NOTE]
> **None of these numbers are measured.** The 12.6 ms budget, the ~37 ms
> sequential figure and the "four buses stop in ~300 ms" claim are all the crate's
> own pacing arithmetic. Four USB-serial adapters on one host is an untested
> configuration — they may share a hub and a USB scheduling quantum, and the
> per-port low-latency flag is best-effort — so treat the cycle as a hypothesis
> until you log `tick.elapsed()` per wheel against real hardware.

With no port arguments it prints usage and returns `Ok(())`, so it too builds without
hardware. Any other count than four exits with status 2 before touching a port.

> [!CAUTION]
> With four port arguments it spins four wheels at 60 RPM for one second. Clear them
> first.

## `usage_doc_check.rs` — the compile check behind these docs

Not meant to be run: its `main` is empty and every function is `#[allow(dead_code)]`.
Each function mirrors one snippet from the library documentation — `query_example`,
`drive_example`, `transact_example`, `modes_example`, `bus_example`,
`multi_motor_example`, `fleet_example`, `timing_example`, `strict_crc_example`,
`position_mirror_example`, `odometry_example`, `budgeting_example`,
`slew_example`, `low_latency_example`, `mock_example`.

The point is that CI builds it (`cargo build --workspace --all-targets`), so a
documented signature that drifts from the real API breaks the build rather than
quietly misleading a reader. If you change a public signature, this is the file that
will tell you which docs to update.

Keep it in sync when you edit the [Library guide]({{< relref "../library" >}}) —
that's the contract described in [Internals]({{< relref "../internals" >}}).
