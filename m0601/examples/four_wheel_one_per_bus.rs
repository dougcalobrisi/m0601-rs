//! `four_wheel_minimal` with a twist: every wheel on its *own* RS485 adapter.
//!
//! Same four wheels, same drive → poll → stop cycle, but four serial ports
//! instead of one. Two things change. Each wheel gets a private wire *and*
//! a private thread, so every wheel is driven and polled every cycle with
//! no bus to share — the single-bus example can only afford one poll per
//! cycle. And "stop all" now spans buses, which is what [`Fleet`] is for:
//! it runs each bus's stop sequence at the same time, so four buses stop
//! in the same ~300 ms as one.
//!
//! The thread per bus is not decoration. A serial exchange is wall-clock
//! time — the reply wait is a sleep — so four drive-plus-poll exchanges
//! done in turn on one thread take ~37 ms, nearly twice the 20 ms cycle,
//! and every wheel would coast. Four buses only pay off if they are
//! *used* in parallel.
//!
//! **Unmeasured.** Every figure above is the crate's own pacing arithmetic
//! (`bus_period`, the stop sequence's nominal rounds), not a capture from
//! four adapters. Four USB-serial devices on one host is a different
//! machine from one: they may share a hub and a USB scheduling quantum,
//! and the kernel's per-port latency flag is best-effort. Before trusting
//! the cycle, measure it — log `tick.elapsed()` per wheel for a run and
//! look at the tail, the way `m0601/tests/hardware.rs` captures do.
//!
//! Run against hardware (one motor per adapter, ports in FL, FR, RL, RR order):
//!
//! ```text
//! cargo run --example four_wheel_one_per_bus -- /dev/ttyUSB0 /dev/ttyUSB1 /dev/ttyUSB2 /dev/ttyUSB3
//! ```
//!
//! With no port arguments it prints usage and exits cleanly, so
//! `cargo build --examples` needs no hardware. Any other count than four
//! is a mistake and exits with status 2 without touching a port.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use m0601::{Bus, Fleet, M0601, Mode, SerialTransport, bus_period, drive_floor};

/// How long a poll waits for the motor's reply. Generous compared with the
/// single-bus example: the bus has nothing else to do this cycle.
const REPLY_WAIT: Duration = Duration::from_millis(5);

/// Four wheels: corner name, RS485 id, and whether this corner is a
/// mirror-image build (the right side of the chassis). With one motor per
/// adapter the id only has to be unique on its own bus, so a fleet of
/// factory-default `1`s is fine — no `set_id` step at commissioning.
const WHEELS: [(&str, u8, bool); 4] = [
    ("FL", 1, false),
    ("FR", 1, true), // mirrored
    ("RL", 1, false),
    ("RR", 1, true), // mirrored
];

fn main() -> m0601::Result<()> {
    let ports: Vec<String> = std::env::args().skip(1).collect();
    if ports.len() != WHEELS.len() {
        eprintln!(
            "usage: four_wheel_one_per_bus <FL-port> <FR-port> <RL-port> <RR-port>   \
             e.g. /dev/ttyUSB0 /dev/ttyUSB1 /dev/ttyUSB2 /dev/ttyUSB3"
        );
        if ports.is_empty() {
            return Ok(());
        }
        eprintln!("expected {} ports, got {}", WHEELS.len(), ports.len());
        std::process::exit(2);
    }

    // One bus per wheel. The default idle gap is left alone: nothing else
    // shares the wire, so there is no budget to squeeze.
    let mut fleet = Fleet::new();
    let mut wheels: Vec<M0601<SerialTransport>> = Vec::with_capacity(WHEELS.len());
    for (port, &(_, id, mirror)) in ports.iter().zip(&WHEELS) {
        let bus = Bus::open(port, Duration::from_millis(150))?;
        wheels.push(bus.motor(id)?.mirrored(mirror));
        fleet.push(bus, [id]);
    }

    // Arm the stop guard before anything moves — its `Drop` is the crate's
    // `Fleet::safe_stop_all`, so a `?` early-return or a panic anywhere
    // below still lands on a fleet-wide, in-step stop. Then switch every
    // bus into velocity mode — concurrently, ~100 ms for the whole fleet.
    let _stop = fleet.stop_guard();
    fleet.set_mode_all(Mode::Velocity)?;

    // Budget each wire before moving. Per bus it is one drive plus one poll:
    // ~12.6 ms at the default 2.5 ms gap and 5 ms reply wait, inside the
    // 20 ms cycle with room for jitter. That is the whole of what each
    // thread below puts on its wire per cycle. The cycle itself must still
    // sit at or under the 50 Hz coast floor.
    let cycle = Duration::from_millis(20);
    for (bus, _) in fleet.buses() {
        let need = bus_period(1, 1, bus.min_gap(), REPLY_WAIT);
        assert!(
            need < cycle && cycle <= drive_floor(),
            "cycle {cycle:?} cannot carry {need:?} of bus traffic under the {:?} floor",
            drive_floor()
        );
    }

    // Drive all four at 60 RPM for one second, one thread per wheel, each
    // running its own 20 ms cycle: drive, poll, sleep the remainder. The
    // threads never touch each other's bus, so the only thing they share
    // is the `cancel` flag: the first wheel to fail raises it, and the
    // other three see it within one cycle and leave their loops — rather
    // than driving three corners against a coasting fourth for the rest
    // of the second. The scope joins them all before `main` continues, so
    // the failure reaches the stop guard with every loop already exited.
    let cancel = AtomicBool::new(false);
    let results: Vec<m0601::Result<()>> = std::thread::scope(|scope| {
        let handles: Vec<_> = wheels
            .iter_mut()
            .zip(&WHEELS)
            .map(|(wheel, &(corner, _, _))| {
                let cancel = &cancel;
                scope.spawn(move || -> m0601::Result<()> {
                    let outcome = drive_for(wheel, corner, cycle, Duration::from_secs(1), cancel);
                    if outcome.is_err() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    outcome
                })
            })
            .collect();
        handles
            .into_iter()
            // A wheel thread only fails to join if it panicked; re-raise
            // that rather than report the wheel as having driven cleanly.
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic_payload| std::panic::resume_unwind(panic_payload))
            })
            .collect()
    });
    results.into_iter().collect::<m0601::Result<()>>()?;

    // `_stop` drops here and stops the fleet in step; this is also the path
    // a `?` above would have taken.
    Ok(())
}

/// One wheel's loop: drive, poll, sleep the remainder of `cycle`, until
/// `duration` has passed or `cancel` is raised. Returns the first error.
fn drive_for(
    wheel: &mut M0601<SerialTransport>,
    corner: &str,
    cycle: Duration,
    duration: Duration,
    cancel: &AtomicBool,
) -> m0601::Result<()> {
    let start = Instant::now();
    while start.elapsed() < duration && !cancel.load(Ordering::Relaxed) {
        let tick = Instant::now();
        wheel.drive_velocity(60)?;
        if let Some(feedback) = wheel.query_with(REPLY_WAIT)? {
            println!(
                "{corner} -> {:+} RPM, {} faults",
                feedback.speed_rpm, feedback.faults
            );
        }
        if let Some(remaining) = cycle.checked_sub(tick.elapsed()) {
            std::thread::sleep(remaining);
        }
    }
    Ok(())
}
