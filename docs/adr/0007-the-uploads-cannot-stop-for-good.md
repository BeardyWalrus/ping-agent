# 0007. The uploads can't stop for good

- Status: Accepted
- Date: 2026-12-18

## Context

The ping history goes to the desk box from its own thread (ADR 0004), once a
minute. On 18 Dec 2026 it stopped at 12:12 while the lock-state posts carried
on, so the thread had either died or was waiting forever. It waited on netsh
with no limit (ADR 0006), and a panic in a round ended it. The owner had no
sign of it short of the desk box's Network page.

## Decision

Anything a background round waits on outside PingAgent gets a time limit
(netsh: 5 s, then killed), and each upload round runs inside `catch_unwind`
so one bad round can't end the thread. After a failed round the box is asked
afresh where to carry on from.

## Consequences

- A stuck netsh costs one round's `wifi`, not the uploads.
- A bug that panics every round still sends nothing, but the app keeps
  running and recovers as soon as the cause goes away.
- New background threads follow the same rule: no wait without a limit, and
  a round can't end the thread.
