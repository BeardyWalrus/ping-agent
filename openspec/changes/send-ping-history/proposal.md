# Proposal: send the ping history to the desk box

## Why

The owner thinks the PingAgent history shows a problem with his home network
and wants to diagnose it. Today the history lives only in daily CSV files on
the PC, which are hard to read across days and can't be compared with
anything else. local-docker (the desk box) now has a Network page
(local-docker PR 344, its ADR 0140) that stores pings from several sources,
including its own wired pings to the router and the internet, and says
whether loss points at the PC's Wi-Fi, the router or the broadband line. It
needs the PC's pings to do that.

## What changes

- **Upload the history.** Once a minute, while desk reporting is on, a
  `desk_url` is set, history is kept and the new `desk_pings` setting is on,
  PingAgent posts the history rows the box doesn't have yet to
  `POST <desk_url>/api/net/pings`, with the desk token, as
  `{"source": "pc", "host": <host>, "samples": [[unix time, rtt ms or null, "reply"|"timeout"|"error"], ...]}`.
- **Carry on where the box left off.** It learns where to start by posting an
  empty batch first: the reply's `last` is the newest time the box holds for
  this PC and host. The first upload reaches back at most 7 days. Rows go in
  batches of 2000 (the box takes up to 5000). A failure isn't retried early;
  the next round asks again. The box ignores rows it already has.
- **Only the current host.** Rows for an earlier host stay on the PC.
- **A setting.** `desk_pings`, on by default (old config files load with it
  on). It isn't in the Settings window; turning off desk reporting stops it.

## Impact

- `src/upload.rs` (new): `body`, `sample`, `parse_last`, `post`, `round`,
  `run_uploader`, with tests against a fake box and a real local server.
- `src/config.rs`: `desk_pings`.
- `src/app.rs`: starts the upload thread; the Settings save keeps
  `desk_pings` as it is.
- README: the setting and a "Ping history on the box" section.
- Version 0.6.0. ADR 0004.
