//! Upstream-owned native-command containment contract.
//!
//! The current implementation intentionally has no backend. Callers must not
//! silently downgrade to a process-group-only implementation: a maintainer
//! must land one of the backends described by [`NativeCommandContainmentContract`]
//! before native command execution is enabled again.

use std::io;
use std::time::Duration;

pub const CONTRACT_VERSION: &str = "codex-native-command-containment-v1";
pub const CONTAINMENT_ROOT_ENV: &str = "CODEX_EXEC_CGROUP_ROOT";
pub const DEFAULT_CPU_MAX: &str = "100000 100000";
pub const DEFAULT_MEMORY_MAX: &str = "536870912";
pub const DEFAULT_PIDS_MAX: &str = "256";
pub const TERM_GRACE_PERIOD: Duration = Duration::from_secs(5);
pub const MAX_CLEANUP_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeContainmentBackend {
    CgroupV2,
    SystemdTransientUnit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeCommandContainmentContract {
    pub backend: NativeContainmentBackend,
    pub cpu_max: &'static str,
    pub memory_max: &'static str,
    pub pids_max: &'static str,
    pub term_grace: Duration,
    pub cleanup_wait: Duration,
}

impl NativeCommandContainmentContract {
    pub const fn required() -> Self {
        Self {
            backend: NativeContainmentBackend::CgroupV2,
            cpu_max: DEFAULT_CPU_MAX,
            memory_max: DEFAULT_MEMORY_MAX,
            pids_max: DEFAULT_PIDS_MAX,
            term_grace: TERM_GRACE_PERIOD,
            cleanup_wait: MAX_CLEANUP_WAIT,
        }
    }
}

/// Identity captured at spawn time. A later PID/PGID lookup is not a safe
/// substitute because the kernel may have reused either identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub pgid: u32,
    pub start_time_ticks: u64,
}

/// A process-group signal is permitted only for the exact captured process
/// identity. The cgroup/transient-unit kill remains authoritative for all
/// descendants and must not resolve a PGID from a reused PID.
pub fn process_group_identity_matches(
    captured: ProcessIdentity,
    current: ProcessIdentity,
) -> bool {
    captured == current
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanupStep {
    SendTermToContainment,
    AwaitTermGrace,
    KillContainment,
    AwaitChildClose,
    AwaitCgroupEmpty,
    CloseStdoutWire,
    CloseStderrWire,
}

/// Required bounded cleanup order for timeout, cancellation, and spawn-error
/// paths. Implementations may perform wire closure concurrently, but they may
/// not report completion before child close and cgroup emptiness are observed.
pub const fn cleanup_contract_steps() -> [CleanupStep; 7] {
    [
        CleanupStep::SendTermToContainment,
        CleanupStep::AwaitTermGrace,
        CleanupStep::KillContainment,
        CleanupStep::AwaitChildClose,
        CleanupStep::AwaitCgroupEmpty,
        CleanupStep::CloseStdoutWire,
        CleanupStep::CloseStderrWire,
    ]
}

/// Native execution is fail-closed until the upstream/platform backend exists.
pub fn require_native_command_containment() -> io::Result<NativeCommandContainmentContract> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "{CONTRACT_VERSION}: native command execution requires a per-invocation cgroup v2 or systemd transient-unit backend; {CONTAINMENT_ROOT_ENV} is a host delegation contract, not an enablement switch"
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_ignoring_grandchild_requires_descendant_and_wire_cleanup() {
        let steps = cleanup_contract_steps();
        assert_eq!(steps[0], CleanupStep::SendTermToContainment);
        assert_eq!(steps[1], CleanupStep::AwaitTermGrace);
        assert_eq!(steps[2], CleanupStep::KillContainment);
        assert_eq!(steps[3], CleanupStep::AwaitChildClose);
        assert_eq!(steps[4], CleanupStep::AwaitCgroupEmpty);
        assert!(steps.contains(&CleanupStep::CloseStdoutWire));
        assert!(steps.contains(&CleanupStep::CloseStderrWire));
        assert_eq!(TERM_GRACE_PERIOD, Duration::from_secs(5));
        assert_eq!(MAX_CLEANUP_WAIT, Duration::from_secs(5));
    }

    #[test]
    fn pgid_reuse_is_not_a_target() {
        let captured = ProcessIdentity {
            pid: 100,
            pgid: 100,
            start_time_ticks: 1,
        };
        let reused = ProcessIdentity {
            pid: 100,
            pgid: 100,
            start_time_ticks: 2,
        };
        assert!(!process_group_identity_matches(captured, reused));
        assert!(process_group_identity_matches(captured, captured));
    }

    #[test]
    fn bounded_fixture_contract_has_caps() {
        let contract = NativeCommandContainmentContract::required();
        assert_eq!(contract.cpu_max, "100000 100000");
        assert_eq!(contract.memory_max, "536870912");
        assert_eq!(contract.pids_max, "256");
        assert!(require_native_command_containment().is_err());
    }
}
