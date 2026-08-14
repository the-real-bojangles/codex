# Native command containment contract

Native Code Mode command execution is disabled until the upstream Codex
backend and the host platform agree on this contract. The current process
group implementation is not an acceptable substitute and must not be enabled
by setting an environment variable.

The owning upstream implementation must provide one isolated containment unit
per invocation:

- Linux: a delegated cgroup v2 child, or a `systemd-run` transient scope/unit
  that owns the command before it can create descendants. Write bounded
  `cpu.max`, `memory.max`, and `pids.max` values before attach/spawn. The
  current contract defaults are `100000 100000`, `536870912`, and `256`.
- Other platforms must use an equivalent atomic job-containment primitive. For
  example, a Windows Job Object must own the process before it is resumed; a
  macOS implementation must use the platform-supported equivalent with the
  same attach-before-exec and empty-job guarantees. A process group alone is
  not an equivalent.
- Capture the cgroup inode plus pidfd, or the transient-unit/platform-job
  identity, at spawn. Descendant cleanup must target that identity, never a
  PID-resolved PGID.
- If a PGID signal is used as a secondary optimization, capture PID, PGID,
  and Linux `/proc/<pid>/stat` start time at spawn and compare all three
  immediately before signaling. A mismatch means “do not signal”; use the
  containment unit instead. This prevents PGID-reuse targeting.
- On timeout, cancellation, and spawn/error paths: send TERM to the
  containment unit, wait at most five seconds, then write `1` to Linux
  `cgroup.kill` (or use the equivalent atomic platform-job kill operation).
  Await child close, then wait for `cgroup.events` to report `populated 0` (or
  the equivalent empty-job barrier), and close both stdout and stderr wires
  before reporting completion. Every wait has a finite five-second cleanup
  bound. Any TERM/KILL/identity/barrier/error failure is bounded and
  fail-closed: return an error and do not enable another native invocation.
- Keep the existing finite command deadline (120 seconds by default, capped at
  30 minutes) and the bounded stdout/stderr/aggregate output caps. Preserve
  same-job serialization so a second invocation cannot overlap an active one.

The host handoff is `CODEX_EXEC_CGROUP_ROOT` only when a delegated cgroup v2
backend is actually installed. It is not an enablement or confirmation flag.
The current code returns an explicit unsupported error at the native command
boundaries until that upstream-owned backend lands.

Required bounded fixtures are sanitized and must never contain the recovered
incident payload: a 2-second command deadline around a TERM-ignoring
grandchild repeated 100 times, a
maximum-depth-3 self-spawner, a loopback-only DNS black-hole (or an isolated
network namespace), and zero-residual-descendant assertions for detached and
double-fork children, including stdout/stderr wire closure.

Native Code Mode remains disabled. Neither a hold lift nor a confirmation may
become true until the accepted Codex binary identity has been independently
attested against this contract.
