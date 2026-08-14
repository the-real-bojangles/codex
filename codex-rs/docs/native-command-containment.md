# Native command containment contract

Native Code Mode command execution is disabled until the upstream Codex
backend and the host platform agree on this contract. The current process
group implementation is not an acceptable substitute and must not be enabled
by setting an environment variable.

The owning upstream implementation must provide one isolated containment unit
per invocation:

- Linux: a delegated cgroup v2 child, or a `systemd-run` transient scope/unit
  that owns the command before it can create descendants.
- The unit must set bounded `cpu.max`, `memory.max`, and `pids.max` values
  before attach/spawn. The current contract defaults are `100000 100000`,
  `536870912`, and `256` respectively.
- Capture the cgroup inode or transient-unit identity at spawn. Descendant
  cleanup must target that identity, never a PID-resolved PGID.
- If a PGID signal is used as a secondary optimization, capture PID, PGID,
  and Linux `/proc/<pid>/stat` start time at spawn and compare all three
  immediately before signaling. A mismatch means “do not signal”; use the
  containment unit instead. This prevents PGID-reuse targeting.
- On timeout, cancellation, and spawn/error paths: send TERM to the
  containment unit, wait at most five seconds, then use cgroup.kill or the
  transient-unit stop/kill operation. Await child close, await an empty
  cgroup/unit, and close both stdout and stderr wires before reporting
  completion. Every wait has a finite five-second cleanup bound.
- Keep the existing finite command deadline (120 seconds by default, capped at
  30 minutes) and the bounded stdout/stderr/aggregate output caps. Preserve
  same-job serialization so a second invocation cannot overlap an active one.

The host handoff is `CODEX_EXEC_CGROUP_ROOT` only when a delegated cgroup v2
backend is actually installed. It is not an enablement or confirmation flag.
The current code returns an explicit unsupported error at the native command
boundaries until that upstream-owned backend lands.

Required bounded fixtures are sanitized and must never contain the recovered
incident payload: a 2-second TERM-ignoring grandchild, 100 repetitions, a
maximum-depth-3 self-spawner, an isolated DNS black-hole, and a zero-residual-
descendant assertion including stdout/stderr wire closure.
