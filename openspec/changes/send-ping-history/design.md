# Design: send the ping history to the desk box

## Push, not pull

The network is all DHCP and the PC isn't reachable from the box by a fixed
address, so the box can't fetch the CSVs. PingAgent already pushes its lock
state to the box with the desk token; the history goes the same way, to a
second endpoint, on its own thread so a slow upload never delays a presence
post.

## Asking where to carry on

PingAgent keeps no record of what it has sent. The box is the record: an
empty post returns `last`, and only rows after it are sent. This survives a
reinstall, a new PC config or the box losing its data, and a crash halfway
through a batch only means a few rows are sent twice, which the box skips
(its key is source, host and time). After a successful post the reply's
`last` is remembered, so a quiet minute costs nothing; after any failure the
next round asks again.

## Limits

- 7 days back at most, the default `history_days`.
- 2000 rows a post, about 60 KB; a 10 second timeout; no redirects followed,
  as for the presence post.
- Times go as whole Unix seconds, as the CSV keeps them.
