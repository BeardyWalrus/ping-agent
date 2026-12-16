# 0006. The Wi-Fi access point comes from netsh and rides on the ping posts

- Status: Accepted
- Date: 2026-12-16

## Context

The desk box's Network page puts drop-outs that two devices share down to the
Wi-Fi unit they share (local-docker ADR 0221). It knows each board's unit but
not the PC's.

## Decision

PingAgent reads `netsh wlan show interfaces` once an upload round, with no
console window, and adds the connected interface's BSSID and RSSI (or its
Signal % turned into dBm) as `wifi` on that round's posts to
`POST /api/net/pings`. No new endpoint, setting or permission: the history is
already sent with the desk token.

## Consequences

- The Network page shows the PC on its unit within a minute or two of the
  update, with no setting for the owner.
- netsh's key names are English; a Windows in another language sends no
  `wifi` and everything else carries on.
- Running netsh each minute costs a few milliseconds.
