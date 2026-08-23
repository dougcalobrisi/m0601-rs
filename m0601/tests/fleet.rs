//! [`Fleet`] behavior: the multi-bus group operations must send exactly what
//! the single-bus ones send on each bus, validate up front, and actually run
//! the buses concurrently rather than in turn.

// Test helpers may assert; the workspace no-panic lints target library code.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use m0601::transport::Transport;
use m0601::{Bus, Error, Fleet, MockTransport, Mode, Result, StopGuard};

const TIMEOUT: Duration = Duration::from_millis(150);

fn mock_bus() -> Bus<MockTransport> {
    Bus::with_transport(MockTransport::default(), TIMEOUT)
}

/// What a lone `Bus` sends for `op` — the reference each fleet member is
/// compared against.
fn frames_of(op: impl FnOnce(&Bus<MockTransport>)) -> Vec<Vec<u8>> {
    let bus = mock_bus();
    op(&bus);
    bus.into_transport().unwrap().sent
}

/// Tear a fleet down into the frames each bus saw, in bus order.
fn frames_per_bus(fleet: Fleet<MockTransport>) -> Vec<Vec<Vec<u8>>> {
    let buses: Vec<Bus<MockTransport>> = fleet.buses().map(|(bus, _)| bus.clone()).collect();
    drop(fleet);
    buses
        .into_iter()
        .map(|bus| bus.into_transport().expect("last handle").sent)
        .collect()
}

#[test]
fn safe_stop_all_sends_each_bus_exactly_what_a_lone_bus_sends() {
    let fleet = Fleet::new()
        .with_bus(mock_bus(), [0x01, 0x02])
        .with_bus(mock_bus(), [0x01]);
    fleet.safe_stop_all();

    let [left, right] = frames_per_bus(fleet).try_into().unwrap();
    assert_eq!(left, frames_of(|bus| bus.safe_stop_all(&[0x01, 0x02])));
    assert_eq!(right, frames_of(|bus| bus.safe_stop_all(&[0x01])));
}

#[test]
fn set_mode_all_sends_each_bus_exactly_what_a_lone_bus_sends() {
    let fleet = Fleet::new()
        .with_bus(mock_bus(), [0x03])
        .with_bus(mock_bus(), [0x01, 0x02]);
    fleet.set_mode_all(Mode::Current).unwrap();

    let [first_bus_frames, second_bus_frames] = frames_per_bus(fleet).try_into().unwrap();
    assert_eq!(
        first_bus_frames,
        frames_of(|bus| bus.set_mode_all(&[0x03], Mode::Current).unwrap())
    );
    assert_eq!(
        second_bus_frames,
        frames_of(|bus| bus.set_mode_all(&[0x01, 0x02], Mode::Current).unwrap())
    );
}

#[test]
fn set_mode_all_validates_every_bus_before_sending_anything() {
    let fleet = Fleet::new()
        .with_bus(mock_bus(), [0x01])
        .with_bus(mock_bus(), [0xFF]);
    assert!(matches!(
        fleet.set_mode_all(Mode::Velocity),
        Err(Error::InvalidId(0xFF))
    ));
    for sent in frames_per_bus(fleet) {
        assert!(sent.is_empty(), "a frame went out before validation failed");
    }
}

#[test]
fn set_mode_all_reports_an_io_failure_but_finishes_the_other_buses() {
    let broken = Bus::with_transport(
        MockTransport {
            fail_io: true,
            ..MockTransport::default()
        },
        TIMEOUT,
    );
    let fleet = Fleet::new()
        .with_bus(broken, [0x01])
        .with_bus(mock_bus(), [0x01]);
    assert!(matches!(
        fleet.set_mode_all(Mode::Velocity),
        Err(Error::Io(_))
    ));

    let [_, healthy] = frames_per_bus(fleet).try_into().unwrap();
    assert_eq!(
        healthy,
        frames_of(|bus| bus.set_mode_all(&[0x01], Mode::Velocity).unwrap())
    );
}

#[test]
fn safe_stop_all_attempts_every_bus_on_io_failure() {
    let fleet = Fleet::new().with_bus(
        Bus::with_transport(
            MockTransport {
                fail_io: true,
                ..MockTransport::default()
            },
            TIMEOUT,
        ),
        [0x01],
    );
    fleet.safe_stop_all(); // must not panic or bail
    let [sent] = frames_per_bus(fleet).try_into().unwrap();
    assert_eq!(sent, frames_of(|bus| bus.safe_stop_all(&[0x01])));
}

#[test]
fn an_empty_fleet_is_a_no_op() {
    let fleet: Fleet<MockTransport> = Fleet::new();
    assert!(fleet.is_empty());
    fleet.safe_stop_all();
    assert!(fleet.set_mode_all(Mode::Velocity).is_ok());
}

#[test]
fn ids_are_listed_bus_by_bus_and_may_repeat() {
    let fleet = Fleet::new()
        .with_bus(mock_bus(), [0x01, 0x02])
        .with_bus(mock_bus(), [0x01]);
    assert_eq!(fleet.len(), 2);
    assert_eq!(fleet.ids().collect::<Vec<_>>(), [0x01, 0x02, 0x01]);
}

#[test]
fn clones_share_the_underlying_ports() {
    let fleet = Fleet::new().with_bus(mock_bus(), [0x01]);
    let guard = fleet.clone();
    guard.safe_stop_all();
    drop(guard);
    let [sent] = frames_per_bus(fleet).try_into().unwrap();
    assert!(!sent.is_empty(), "the clone's frames went to the same port");
}

#[test]
fn stop_guard_stops_the_fleet_on_drop_and_not_before() {
    let fleet = Fleet::new()
        .with_bus(mock_bus(), [0x01])
        .with_bus(mock_bus(), [0x02]);
    let guard = fleet.stop_guard();
    assert_eq!(guard.fleet().len(), 2);
    for (bus, _) in fleet.buses() {
        assert!(
            bus.clone().into_transport().is_none(),
            "guard shares the port rather than copying it"
        );
    }
    drop(guard);

    let [left, right] = frames_per_bus(fleet).try_into().unwrap();
    assert_eq!(left, frames_of(|bus| bus.safe_stop_all(&[0x01])));
    assert_eq!(right, frames_of(|bus| bus.safe_stop_all(&[0x02])));
}

#[test]
fn stop_guard_fires_on_early_return() {
    let fleet = Fleet::new().with_bus(mock_bus(), [0x01]);
    let body = |fleet: Fleet<MockTransport>| -> Result<()> {
        let _stop = StopGuard::new(fleet);
        Err(Error::InvalidId(0xFF))?;
        unreachable!("the `?` above returns")
    };
    assert!(body(fleet.clone()).is_err());
    let [sent] = frames_per_bus(fleet).try_into().unwrap();
    assert_eq!(sent, frames_of(|bus| bus.safe_stop_all(&[0x01])));
}

/// A transport whose pacing is real, so a stop sequence takes its true
/// ~300 ms. Counts frames only.
#[derive(Default)]
struct PacedTransport {
    frames: usize,
}

impl Transport for PacedTransport {
    fn send(&mut self, _data: &[u8]) -> Result<()> {
        self.frames += 1;
        Ok(())
    }

    fn send_recv(&mut self, _data: &[u8], _wait: Duration) -> Result<Vec<u8>> {
        self.frames += 1;
        Ok(Vec::new())
    }
}

#[test]
fn buses_stop_concurrently_not_in_turn() {
    // The reference is a one-bus *fleet*, so thread spawn and join are on
    // both sides of the comparison and only the concurrency differs.
    let single = Fleet::new().with_bus(
        Bus::with_transport(PacedTransport::default(), TIMEOUT),
        [0x01],
    );
    let started = Instant::now();
    single.safe_stop_all();
    let one_bus = started.elapsed();

    let fleet = Fleet::new()
        .with_bus(
            Bus::with_transport(PacedTransport::default(), TIMEOUT),
            [0x01],
        )
        .with_bus(
            Bus::with_transport(PacedTransport::default(), TIMEOUT),
            [0x01],
        )
        .with_bus(
            Bus::with_transport(PacedTransport::default(), TIMEOUT),
            [0x01],
        );
    let started = Instant::now();
    fleet.safe_stop_all();
    let three_buses = started.elapsed();

    // Sequential would be ~3× (~900 ms); concurrent is ~1× (~300 ms). A
    // bound of 2× sits a full stop sequence below the sequential runtime,
    // so a regression to bus-after-bus cannot slip through on scheduler
    // jitter, while still leaving a loaded CI runner ~300 ms of slack over
    // the concurrent ideal.
    assert!(
        three_buses < one_bus * 2,
        "three buses took {three_buses:?} against {one_bus:?} for one — not concurrent"
    );
}
