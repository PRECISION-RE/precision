//! The native stack the stored-bytes gate runs on: one owner of its size per build profile, and the calibration that
//! proves the requested size is honoured before any completed-run proof relies on it.
//!
//! A thread asked for `B` bytes keeps less than `B` for its own code: one guard page, the bytes the runtime reserves
//! for its overflow handler, and the frames between the thread's start and its body. The calibration runs a burner
//! that consumes a chosen amount of stack in a child process (the running test binary, re-run through its own path),
//! because a burner past the usable size ends the process. A burner below the derived usable size must complete and
//! one above it must end abnormally with the runtime's overflow message; a size that fails either is not a size the
//! completed-run proof may use.
//!
//! The completed run is a child process too: one that overflows fails its own test and leaves the others running.

#![cfg(test)]

use std::hint::black_box;
use std::process::Command;
use std::sync::OnceLock;

/// Stack requested for the gate thread, in bytes: the size the completed-run proof of every stored root is run on.
///
/// The crate owns the size per build profile as [`precision_project_format::STORED_ROOT_STACK_BYTES`], so the proof and
/// the callers that measure their depth against it read one value. The size is not a limit on any input: it is the
/// stack on which the deepest accepted model path of each root was shown to complete.
const GATE_STACK_BYTES: usize = precision_project_format::STORED_ROOT_STACK_BYTES;

/// Environment variable that makes the calibration child burn: `<requested>:<target>` in bytes.
const BURN_VARIABLE: &str = "PRECISION_GATE_STACK_BURN";

/// Environment variable that makes a test run its work on the gate stack instead of running itself in a child.
const RUN_VARIABLE: &str = "PRECISION_GATE_STACK_RUN";

/// Bytes the runtime keeps for its stack-overflow handler on a spawned thread (`SetThreadStackGuarantee`).
#[cfg(windows)]
const RUNTIME_GUARANTEE_BYTES: usize = 0x5000;

#[cfg(not(windows))]
const RUNTIME_GUARANTEE_BYTES: usize = 0;

/// One guard page below the usable stack of a spawned thread.
#[cfg(windows)]
const GUARD_PAGE_BYTES: usize = 0x1000;

#[cfg(not(windows))]
const GUARD_PAGE_BYTES: usize = 0;

/// Upper bound of the frames between a thread's start and its body that the calibration accepts as measured.
const ENTRY_FRAMES_BOUND: usize = 16 * 1024;

/// Granularity of the bisection that measures the overflow point.
const BISECTION_BYTES: usize = 256;

/// Stack the burner reserves per recursion level.
const BURN_FRAME_BYTES: usize = 512;

/// Address of a local of the calling frame: the stack grows towards lower addresses on the supported targets.
#[inline(never)]
pub(super) fn stack_address() -> usize {
    let marker = 0_u8;
    std::ptr::addr_of!(marker) as usize
}

/// Bytes a thread of `requested` bytes keeps for its own frames: the reserve minus the guard page and the bytes the
/// runtime keeps for its overflow handler.
pub(super) const fn usable_bytes(requested: usize) -> usize {
    requested.saturating_sub(GUARD_PAGE_BYTES + RUNTIME_GUARANTEE_BYTES)
}

/// Recurses until `target` bytes of stack are consumed from `base`, and returns the address reached.
#[inline(never)]
fn burn(base: usize, target: usize) -> usize {
    let mut frame = [0_u8; BURN_FRAME_BYTES];
    black_box(&mut frame);
    let here = stack_address();
    let reached = if base.saturating_sub(here) >= target {
        here
    } else {
        burn(base, target)
    };
    black_box(&frame);
    reached
}

/// The calibration child: burns `target` bytes on a thread of `requested` bytes when the variable names them.
///
/// Run on its own it does nothing, so the suite stays green; the calibration parent runs it with the variable set.
#[test]
fn calibration_burner_child() {
    let Ok(spec) = std::env::var(BURN_VARIABLE) else {
        return;
    };
    let (requested, target) = spec.split_once(':').expect("requested:target");
    let requested: usize = requested.parse().expect("requested bytes");
    let target: usize = target.parse().expect("target bytes");
    std::thread::Builder::new()
        .stack_size(requested)
        .spawn(move || {
            black_box(burn(stack_address(), target));
        })
        .expect("the burner thread starts")
        .join()
        .expect("the burner thread completes");
}

/// What one child run of the burner did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BurnOutcome {
    /// The burner completed and the child succeeded.
    Completed,
    /// The child ended abnormally and reported the runtime's stack-overflow message.
    Overflowed,
}

/// This test binary, set to run the single test `test`.
fn single_test(test: &str) -> Command {
    let executable = std::env::current_exe().expect("the test binary path");
    let mut command = Command::new(executable);
    command.args([test, "--exact", "--nocapture", "--test-threads=1"]);
    command
}

/// Runs the burner in a child process of this test binary.
///
/// # Panics
///
/// When the child cannot be run, or ends abnormally without the overflow message.
fn run_child(requested: usize, target: usize) -> BurnOutcome {
    let module = module_path!()
        .split_once("::")
        .map_or("", |(_, module)| module);
    let output = single_test(&format!("{module}::calibration_burner_child"))
        .env(BURN_VARIABLE, format!("{requested}:{target}"))
        .output()
        .expect("the calibration child runs");
    if output.status.success() {
        return BurnOutcome::Completed;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("has overflowed its stack"),
        "a child that ends abnormally reports the overflow, status {:?}: {stderr}",
        output.status
    );
    BurnOutcome::Overflowed
}

/// The measured behaviour of a requested stack size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Calibration {
    /// Bytes requested for the thread.
    pub(super) requested: usize,
    /// Bytes the derivation says the thread's body may use.
    pub(super) usable: usize,
    /// Burner target, from the thread body, that was the largest to complete.
    pub(super) largest_completed: usize,
    /// Burner target, from the thread body, that was the smallest to overflow.
    pub(super) smallest_overflowed: usize,
}

impl Calibration {
    /// Frames between the start of the thread and its body, measured: the usable size less the overflow point.
    pub(super) const fn entry_frames(&self) -> usize {
        self.usable.saturating_sub(self.smallest_overflowed)
    }

    /// Whether the derivation holds: the burner completes below the usable size less the measured entry frames and
    /// overflows above it, and the entry frames are small.
    pub(super) const fn holds(&self) -> bool {
        self.largest_completed < self.smallest_overflowed
            && self.smallest_overflowed <= self.usable
            && self.entry_frames() <= ENTRY_FRAMES_BOUND
            && self.smallest_overflowed - self.largest_completed <= BISECTION_BYTES
    }
}

/// Measures `requested` by bisecting the burner target between a target that must complete and one that must
/// overflow, both derived from the usable size.
///
/// # Panics
///
/// When the target derived to complete overflows, or the target derived to overflow completes: the requested size is
/// not honoured as derived.
pub(super) fn calibrate(requested: usize) -> Calibration {
    let usable = usable_bytes(requested);
    let mut completes = usable.saturating_sub(ENTRY_FRAMES_BOUND + BURN_FRAME_BYTES);
    let mut overflows = usable + BURN_FRAME_BYTES;
    assert_eq!(
        run_child(requested, completes),
        BurnOutcome::Completed,
        "a burner of {completes} bytes completes on a thread of {requested}"
    );
    assert_eq!(
        run_child(requested, overflows),
        BurnOutcome::Overflowed,
        "a burner of {overflows} bytes overflows a thread of {requested}"
    );
    while overflows - completes > BISECTION_BYTES {
        let middle = completes + (overflows - completes) / 2;
        match run_child(requested, middle) {
            BurnOutcome::Completed => completes = middle,
            BurnOutcome::Overflowed => overflows = middle,
        }
    }
    Calibration {
        requested,
        usable,
        largest_completed: completes,
        smallest_overflowed: overflows,
    }
}

/// The calibration of the gate stack, measured once for this process.
pub(super) fn gate_calibration() -> &'static Calibration {
    static CALIBRATED: OnceLock<Calibration> = OnceLock::new();
    CALIBRATED.get_or_init(|| calibrate(GATE_STACK_BYTES))
}

/// The gate stack size, after it was calibrated once for this process.
///
/// # Panics
///
/// When the size does not calibrate: a completed-run proof never runs on a size that is not honoured as derived.
pub(super) fn calibrated_gate_stack() -> usize {
    let calibration = gate_calibration();
    assert!(
        calibration.holds(),
        "the gate stack of {} bytes is not honoured as derived: {calibration:?}",
        calibration.requested
    );
    calibration.requested
}

/// Runs `work` on a thread of the calibrated gate stack, in a child process, and asserts that it completes.
///
/// `test` is the name of the calling test, which the child process runs again to reach `work`.
///
/// # Panics
///
/// When the stack does not calibrate, or the child fails or overflows.
pub(super) fn on_calibrated_stack(test: &str, work: impl FnOnce() + Send + 'static) {
    if std::env::var_os(RUN_VARIABLE).is_some() {
        // The parent calibrated the size before it started this process.
        std::thread::Builder::new()
            .stack_size(GATE_STACK_BYTES)
            .spawn(work)
            .expect("the gate thread starts")
            .join()
            .expect("the gate thread completes");
        return;
    }
    let requested = calibrated_gate_stack();
    let output = single_test(test)
        .env(RUN_VARIABLE, "1")
        .output()
        .expect("the gate child runs");
    let report = String::from_utf8_lossy(&output.stdout);
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    eprint!("{diagnostics}");
    // A name that matches no test succeeds without running anything.
    assert!(
        output.status.success() && report.contains("test result: ok. 1 passed"),
        "{test} does not complete on the gate stack of {requested} bytes, status {:?}:\n{report}\n{diagnostics}",
        output.status
    );
}
