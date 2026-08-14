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
pub const CGROUP_KILL_FILE: &str = "cgroup.kill";
pub const CGROUP_KILL_VALUE: &str = "1";
pub const CGROUP_EVENTS_FILE: &str = "cgroup.events";
pub const CGROUP_POPULATED_ZERO: &str = "populated 0";
pub const DEFAULT_DEADLINE: Duration = Duration::from_secs(120);
pub const MAX_DEADLINE: Duration = Duration::from_secs(30 * 60);
pub const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
pub const TERM_GRACE_PERIOD: Duration = Duration::from_secs(5);
pub const MAX_CLEANUP_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeContainmentBackend {
    CgroupV2,
    SystemdTransientUnit,
    AtomicPlatformJob,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanupFailurePolicy {
    FailClosed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeCommandContainmentContract {
    pub backend: NativeContainmentBackend,
    pub cpu_max: &'static str,
    pub memory_max: &'static str,
    pub pids_max: &'static str,
    pub attach_before_exec: bool,
    pub deadline: Duration,
    pub max_output_bytes: usize,
    pub same_job_no_overlap: bool,
    pub term_grace: Duration,
    pub cleanup_wait: Duration,
    pub cleanup_failure: CleanupFailurePolicy,
}

impl NativeCommandContainmentContract {
    pub const fn required() -> Self {
        Self {
            backend: NativeContainmentBackend::CgroupV2,
            cpu_max: DEFAULT_CPU_MAX,
            memory_max: DEFAULT_MEMORY_MAX,
            pids_max: DEFAULT_PIDS_MAX,
            attach_before_exec: true,
            deadline: DEFAULT_DEADLINE,
            max_output_bytes: MAX_OUTPUT_BYTES,
            same_job_no_overlap: true,
            term_grace: TERM_GRACE_PERIOD,
            cleanup_wait: MAX_CLEANUP_WAIT,
            cleanup_failure: CleanupFailurePolicy::FailClosed,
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

/// Stable containment identity captured before execution. A PID or PGID alone
/// is never sufficient because either value may be reused by the kernel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContainmentIdentity {
    CgroupV2 { inode: u64, pidfd: u32 },
    TransientUnit(String),
    AtomicPlatformJob { handle: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvocationIdentity {
    pub process: ProcessIdentity,
    pub containment: ContainmentIdentity,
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

pub fn containment_identity_matches(
    captured: &InvocationIdentity,
    current: &InvocationIdentity,
) -> bool {
    captured == current
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanupStep {
    SendTermToContainment,
    AwaitTermGrace,
    KillContainment,
    AwaitChildClose,
    AwaitCgroupPopulatedZero,
    CloseStdoutWire,
    CloseStderrWire,
}

/// Required bounded cleanup order for timeout, cancellation, and spawn-error
/// paths. For Linux cgroup v2, `KillContainment` writes `1` to `cgroup.kill`
/// and `AwaitCgroupPopulatedZero` waits for `cgroup.events` to report
/// `populated 0`. Other platforms must provide the equivalent atomic job
/// termination and empty-job barrier.
pub const fn cleanup_contract_steps() -> [CleanupStep; 7] {
    [
        CleanupStep::SendTermToContainment,
        CleanupStep::AwaitTermGrace,
        CleanupStep::KillContainment,
        CleanupStep::AwaitChildClose,
        CleanupStep::AwaitCgroupPopulatedZero,
        CleanupStep::CloseStdoutWire,
        CleanupStep::CloseStderrWire,
    ]
}

/// Native execution is fail-closed until the upstream/platform backend exists.
pub fn require_native_command_containment() -> io::Result<NativeCommandContainmentContract> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "{CONTRACT_VERSION}: native command execution requires a per-invocation cgroup v2, systemd transient-unit, or equivalent atomic platform-job backend with bounded fail-closed cleanup; {CONTAINMENT_ROOT_ENV} is a host delegation contract, not an enablement switch"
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
        assert_eq!(steps[4], CleanupStep::AwaitCgroupPopulatedZero);
        assert!(steps.contains(&CleanupStep::CloseStdoutWire));
        assert!(steps.contains(&CleanupStep::CloseStderrWire));
        assert_eq!(CGROUP_KILL_FILE, "cgroup.kill");
        assert_eq!(CGROUP_KILL_VALUE, "1");
        assert_eq!(CGROUP_EVENTS_FILE, "cgroup.events");
        assert_eq!(CGROUP_POPULATED_ZERO, "populated 0");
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
    fn cgroup_and_pidfd_identity_is_authoritative() {
        let captured = InvocationIdentity {
            process: ProcessIdentity {
                pid: 100,
                pgid: 100,
                start_time_ticks: 1,
            },
            containment: ContainmentIdentity::CgroupV2 {
                inode: 42,
                pidfd: 7,
            },
        };
        let reused_pidfd = InvocationIdentity {
            containment: ContainmentIdentity::CgroupV2 {
                inode: 42,
                pidfd: 8,
            },
            ..captured.clone()
        };
        assert!(!containment_identity_matches(&captured, &reused_pidfd));
        assert!(containment_identity_matches(&captured, &captured));
    }

    #[test]
    fn bounded_fixture_contract_has_caps() {
        let contract = NativeCommandContainmentContract::required();
        assert_eq!(contract.cpu_max, "100000 100000");
        assert_eq!(contract.memory_max, "536870912");
        assert_eq!(contract.pids_max, "256");
        assert!(contract.attach_before_exec);
        assert_eq!(contract.deadline, Duration::from_secs(120));
        assert!(contract.deadline > Duration::ZERO);
        assert!(contract.deadline <= MAX_DEADLINE);
        assert_eq!(contract.max_output_bytes, 1024 * 1024);
        assert!(contract.same_job_no_overlap);
        assert_eq!(contract.cleanup_failure, CleanupFailurePolicy::FailClosed);
        assert!(require_native_command_containment().is_err());
    }
}
