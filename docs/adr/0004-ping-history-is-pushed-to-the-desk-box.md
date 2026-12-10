# 0004. The ping history is pushed to the desk box, which keeps track of what it has

- Status: Accepted
- Date: 2026-12-10

## Context

The owner wants to diagnose his home network from the ping history, alongside
the desk box's own pings (local-docker's Network page, its ADR 0140). The
history is daily CSV files on the PC. The network is all DHCP, so the box
can't reach the PC to fetch them.

## Decision

PingAgent pushes the history to the box's `POST /api/net/pings` with the desk
token, once a minute, on its own thread. It keeps no record of what it sent:
it asks the box with an empty post, and the reply's `last` says where to carry
on. Rows go as `[unix time, rtt ms or null, result]` for the current host
only, at most 7 days back, 2000 to a post. It's on whenever desk reporting is,
unless `desk_pings` is turned off in config.json.

## Consequences

- The box holds the PC's history for 30 days and can chart and compare it;
  the PC's CSVs stay as they are.
- A reinstall or a lost box database just means a re-send of up to 7 days.
- One more endpoint on the box depends on the desk token.
