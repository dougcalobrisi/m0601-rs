//! [`Fleet`]: group operations across *several* physical buses.
//!
//! A [`Bus`] is one serial port. A machine that gives every wheel its own
//! RS485 adapter has several, and the bus-wide operations
//! ([`Bus::safe_stop_all`], [`Bus::set_mode_all`]) only reach the motors on
//! *their* port. Calling them bus after bus works, but a stop sequence is
//! ~300 ms, so four buses stopped in turn take ~1.2 s with the wheels
//! decelerating out of step — the asymmetric, uncommanded force that
//! [`Bus::safe_stop_all`] interleaves frames to avoid on a single bus.
//!
//! `Fleet` runs the operation on every bus at once (one scoped thread per
//! bus), so N buses stop in nominally the same ~300 ms as one. "Nominally"
//! because that is the sequence's own pacing; how several USB-serial
//! adapters on one host actually behave together has not been measured.

use std::thread;

use crate::error::Result;
use crate::protocol;
use crate::transport::{SerialTransport, Transport};
use crate::types::Mode;

use super::Bus;

/// Several physical buses and the motor IDs on each, treated as one group.
///
/// Build it once at start-up, arm a [`StopGuard`] from it (or clone it
/// into a signal handler — clones share the underlying ports, like [`Bus`]
/// clones), and use it wherever a single-bus application would call the
/// `*_all` methods on its `Bus`. A fleet of one bus sends exactly the
/// frames that bus would send; the differences are that each operation
/// spawns a thread (and allocates for it) and that
/// [`set_mode_all`](Self::set_mode_all) reports only the first failing
/// bus's error.
///
/// ```
/// use std::time::Duration;
/// use m0601::{Bus, Fleet, MockTransport, Mode};
///
/// # fn main() -> m0601::Result<()> {
/// let timeout = Duration::from_millis(150);
/// let left = Bus::with_transport(MockTransport::default(), timeout);
/// let right = Bus::with_transport(MockTransport::default(), timeout);
/// // One motor per adapter: the ID only has to be unique on its own bus.
/// let fleet = Fleet::new().with_bus(left, [1]).with_bus(right, [1]);
/// let _stop = fleet.stop_guard(); // armed before anything moves
/// fleet.set_mode_all(Mode::Velocity)?;
/// // ... drive ...
/// // `_stop` drops here and calls `fleet.safe_stop_all()`.
/// # Ok(())
/// # }
/// ```
pub struct Fleet<T: Transport = SerialTransport> {
    members: Vec<(Bus<T>, Vec<u8>)>,
}

impl<T: Transport> Default for Fleet<T> {
    fn default() -> Self {
        Self::new()
    }
}

// Manual impl, mirroring `Bus`: cloning must not require `T: Clone`.
impl<T: Transport> Clone for Fleet<T> {
    fn clone(&self) -> Self {
        Self {
            members: self.members.clone(),
        }
    }
}

impl<T: Transport> std::fmt::Debug for Fleet<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fleet")
            .field("members", &self.members)
            .finish()
    }
}

impl<T: Transport> Fleet<T> {
    /// An empty fleet.
    pub fn new() -> Self {
        Self {
            members: Vec::new(),
        }
    }

    /// Add a bus and the IDs of the motors on it. IDs are not validated
    /// here — the fallible operations validate, the stop path deliberately
    /// does not (see [`Bus::safe_stop_all`]).
    ///
    /// One member per **physical port**. Several motors on one port belong
    /// in one member's `ids`, where the bus interleaves their frames and
    /// stops them in step. Pushing the same port twice (the same `Bus`, or
    /// clones of it) does not deadlock, but the two members' sequences
    /// then contend for one wire, each pushing the other's frames back —
    /// slower than one member, and no longer in step.
    pub fn push(&mut self, bus: Bus<T>, ids: impl Into<Vec<u8>>) {
        self.members.push((bus, ids.into()));
    }

    /// Builder form of [`push`](Self::push).
    #[must_use]
    pub fn with_bus(mut self, bus: Bus<T>, ids: impl Into<Vec<u8>>) -> Self {
        self.push(bus, ids);
        self
    }

    /// The buses and their IDs, in insertion order.
    pub fn buses(&self) -> impl Iterator<Item = (&Bus<T>, &[u8])> {
        self.members.iter().map(|(bus, ids)| (bus, ids.as_slice()))
    }

    /// Every motor ID in the fleet, bus by bus. IDs are only unique per
    /// bus, so the same number may appear more than once.
    pub fn ids(&self) -> impl Iterator<Item = u8> + '_ {
        self.members.iter().flat_map(|(_, ids)| ids.iter().copied())
    }

    /// Number of buses in the fleet.
    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// `true` if the fleet holds no buses.
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// A [`StopGuard`] over a clone of this fleet. Arm it **before** the
    /// first drive frame goes out.
    pub fn stop_guard(&self) -> StopGuard<T>
    where
        T: Send,
    {
        StopGuard {
            fleet: self.clone(),
        }
    }
}

/// Stops every motor on every bus of a [`Fleet`] when dropped.
///
/// Arm it **before** the first drive frame goes out — then a `?`
/// early-return, a panic, or a normal return between "motors moving" and
/// "loop exited" all land on a fleet-wide, in-step
/// [`Fleet::safe_stop_all`]. Holding one costs nothing until it drops.
/// Build one with [`Fleet::stop_guard`] or directly from a fleet.
///
/// ```
/// use std::time::Duration;
/// use m0601::{Bus, Fleet, MockTransport, Mode, StopGuard};
///
/// # fn main() -> m0601::Result<()> {
/// let bus = Bus::with_transport(MockTransport::default(), Duration::from_millis(150));
/// let fleet = Fleet::new().with_bus(bus, [1, 2]);
/// let _stop = StopGuard::new(fleet.clone());
/// fleet.set_mode_all(Mode::Velocity)?; // a `?` here still stops the fleet
/// # Ok(())
/// # }
/// ```
pub struct StopGuard<T: Transport + Send = SerialTransport> {
    fleet: Fleet<T>,
}

impl<T: Transport + Send> StopGuard<T> {
    /// Wrap `fleet`; its [`safe_stop_all`](Fleet::safe_stop_all) runs on drop.
    pub fn new(fleet: Fleet<T>) -> Self {
        Self { fleet }
    }

    /// The fleet this guard will stop.
    pub fn fleet(&self) -> &Fleet<T> {
        &self.fleet
    }
}

impl<T: Transport + Send> std::fmt::Debug for StopGuard<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StopGuard")
            .field("fleet", &self.fleet)
            .finish()
    }
}

impl<T: Transport + Send> Drop for StopGuard<T> {
    fn drop(&mut self) {
        self.fleet.safe_stop_all();
    }
}

impl<T: Transport + Send> Fleet<T> {
    /// [`Bus::safe_stop_all`] on every bus **concurrently**, so the whole
    /// fleet stops in the same ~300 ms as one bus would.
    ///
    /// Same contract as the single-bus version: a shutdown path that returns
    /// `()`, swallows I/O errors, attempts every frame on every bus, and
    /// never panics. An empty fleet is a no-op. If a thread cannot be
    /// spawned, that bus is stopped inline on the calling thread instead,
    /// alongside the threads that did start — so no bus is ever skipped.
    pub fn safe_stop_all(&self) {
        self.each_concurrently(|bus, ids| bus.safe_stop_all(ids));
    }

    /// [`Bus::set_mode_all`] on every bus concurrently (~100 ms total
    /// regardless of bus or motor count).
    ///
    /// Every ID on every bus is validated before any frame is sent, so a
    /// bad ID fails the whole call untouched. An I/O error on one bus does
    /// not interrupt the others: every bus runs to completion, then the
    /// error from the first failing bus *in insertion order* is returned
    /// (others are dropped). As with the single-bus call, an `Err` means the
    /// group's mode may be inconsistent: recover by re-issuing or with
    /// [`safe_stop_all`](Self::safe_stop_all).
    pub fn set_mode_all(&self, mode: Mode) -> Result<()> {
        for id in self.ids() {
            protocol::validate_id(id)?;
        }
        let results = self.each_concurrently(|bus, ids| bus.set_mode_all(ids, mode));
        results.into_iter().collect()
    }

    /// Run `op` on every bus at once and collect the results in bus order.
    ///
    /// A bus whose thread fails to spawn runs `op` on the calling thread
    /// after the others have been started, so no bus is ever skipped.
    fn each_concurrently<R, F>(&self, op: F) -> Vec<R>
    where
        R: Send,
        F: Fn(&Bus<T>, &[u8]) -> R + Sync,
    {
        thread::scope(|scope| {
            // Pass 1: start every bus that can get a thread. A member whose
            // spawn fails keeps its slot as `Err(member)` so pass 2 runs it
            // inline, in the same position — the output is one result per
            // member, in member order, by construction.
            let started: Vec<_> = self
                .members
                .iter()
                .enumerate()
                .map(|(index, member)| {
                    let op = &op;
                    let (bus, ids) = member;
                    thread::Builder::new()
                        .name(format!("m0601-fleet-{index}"))
                        .spawn_scoped(scope, move || op(bus, ids.as_slice()))
                        .map_err(|_spawn_error| member)
                })
                .collect();
            // Pass 2: run the inline fallbacks now, while the spawned
            // threads are still going, so a bus without a thread still
            // stops in step with the others.
            let settled: Vec<_> = started
                .into_iter()
                .map(|slot| slot.map_err(|(bus, ids)| op(bus, ids.as_slice())))
                .collect();
            // Pass 3: join. Each slot yields exactly one `R`.
            settled
                .into_iter()
                .map(|slot| match slot {
                    Ok(handle) => handle.join().unwrap_or_else(|panic_payload| {
                        // `op` is one of the library's own no-panic
                        // operations, so this is unreachable in practice; a
                        // panicking user `Transport` must not turn into a
                        // silently missing result, so re-raise it here.
                        std::panic::resume_unwind(panic_payload)
                    }),
                    Err(inline_result) => inline_result,
                })
                .collect()
        })
    }
}
