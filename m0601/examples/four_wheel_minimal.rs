//! The whole driver in one screen: open a bus, mint one handle per wheel,
//! arm a stop guard, and run a short drive → poll → stop cycle.
//!
//! This is the distilled essence of the `m0601-quad` sample — no TUI, no
//! logger, no safety state machine — so the driver API is the only thing on
//! screen. `m0601-quad` is the same wiring grown into a real application.
//!
//! Run against hardware (four motors at IDs 1–4 on one RS485 adapter):
//!
//! ```text
//! cargo run --example four_wheel_minimal -- /dev/ttyUSB0
//! ```
//!
//! With no port argument it prints usage and exits cleanly, so
//! `cargo build --examples` needs no hardware.

use std::time::{Duration, Instant};

use m0601::{Bus, Fleet, M0601, Mode, SerialTransport, bus_period, drive_floor};

/// Enforced idle gap between frames, tightened from the 2.5 ms default so the
/// cycle below fits. The default's turnaround allowance is an estimate; a real
/// deployment measures its own bus rather than copying this number.
const MIN_GAP: Duration = Duration::from_millis(2);

/// How long a poll waits for the motor's reply — short on purpose, because
/// every millisecond here is a millisecond of the cycle's budget.
const REPLY_WAIT: Duration = Duration::from_millis(2);

/// Four wheels: RS485 id and whether this corner is a mirror-image build
/// (the right side of the chassis). `mirrored(true)` makes `+rpm` mean
/// "forward" on every wheel — the driver negates the setpoint and flips the
/// reported speed underneath, so the app never touches a sign again.
const WHEELS: [(u8, bool); 4] = [
    (1, false), // front-left
    (2, true),  // front-right  (mirrored)
    (3, false), // rear-left
    (4, true),  // rear-right   (mirrored)
];

fn main() -> m0601::Result<()> {
    let Some(port) = std::env::args().nth(1) else {
        eprintln!("usage: four_wheel_minimal <serial-port>   e.g. /dev/ttyUSB0");
        return Ok(());
    };

    // One shared bus. The generous open timeout is the backstop; the drive
    // loop below passes its own short reply wait per poll. The idle gap is
    // tightened from the 2.5 ms default so four drives plus one poll fit the
    // 20 ms cycle below — see the budget assertion after the handles.
    let bus = Bus::open(&port, Duration::from_millis(150))?.with_min_gap(MIN_GAP);
    let ids: Vec<u8> = WHEELS.iter().map(|&(id, _)| id).collect();

    // One handle per wheel, sign convention applied once at construction.
    let mut wheels: Vec<M0601<SerialTransport>> = WHEELS
        .iter()
        .map(|&(id, mirror)| bus.motor(id).map(|m| m.mirrored(mirror)))
        .collect::<m0601::Result<_>>()?;

    // Arm the stop guard before anything moves, so a `?` early-return or a
    // panic still lands on a bus-wide stop. The crate's `StopGuard` works
    // over a `Fleet`; a fleet of this one bus sends exactly the frames
    // `bus.safe_stop_all(&ids)` would. Then switch the group into velocity
    // mode.
    let _stop = Fleet::new().with_bus(bus.clone(), ids.clone()).stop_guard();
    bus.set_mode_all(&ids, Mode::Velocity)?;

    // Drive all four at 60 RPM for one second, resending every ~20 ms (the
    // 50 Hz floor — a wheel coasts if it goes longer than that between
    // frames), and polling one wheel per cycle round-robin with a short wait.
    //
    // Budget the wire before moving: four drive frames plus one poll need
    // ~17.2 ms, which has to fit inside the cycle, and the cycle has to stay
    // at or under the 50 Hz floor. Failing here is failing in the light —
    // the alternative is discovering it as a wheel that stutters.
    let cycle = Duration::from_millis(20);
    let need = bus_period(WHEELS.len() as u32, 1, bus.min_gap(), REPLY_WAIT);
    assert!(
        need < cycle && cycle <= drive_floor(),
        "cycle {cycle:?} cannot carry {need:?} of bus traffic under the {:?} floor",
        drive_floor()
    );
    let start = Instant::now();
    let mut k = 0usize;
    while start.elapsed() < Duration::from_secs(1) {
        let tick = Instant::now();
        for wheel in &mut wheels {
            wheel.drive_velocity(60)?;
        }
        if let Some(fb) = wheels[k].query_with(REPLY_WAIT)? {
            println!(
                "wheel {} -> {:+} RPM, {} faults",
                fb.id, fb.speed_rpm, fb.faults
            );
        }
        k = (k + 1) % wheels.len();
        if let Some(rem) = cycle.checked_sub(tick.elapsed()) {
            std::thread::sleep(rem);
        }
    }

    // `_stop` drops here and stops the group; this is also the path a `?`
    // above would have taken.
    Ok(())
}
