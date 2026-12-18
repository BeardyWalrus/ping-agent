# Keep the ping history uploads going

## Why

On 18 Dec 2026 the desk box got the PC's pings and Wi-Fi point until 12:12,
then nothing, while the same PingAgent kept posting its lock state every 30 s.
The uploads run on their own thread, and that thread can stop for good: it
waits on `netsh wlan show interfaces` with no time limit, and a panic in a
round ends it. Nothing restarts it short of quitting PingAgent.

## What Changes

- netsh gets 5 seconds; if it hasn't answered it's killed and that round goes
  without `wifi`.
- Each upload round is guarded: a panic in it is caught, the box is asked
  where to carry on from next round, and the rounds go on. A poisoned config
  lock is still read.
- Version 0.8.1. Its self-update restarts PingAgent, so a PC stuck like this
  one starts sending again with no step from the owner.

## Impact

`src/wifi.rs`, `src/upload.rs`, `Cargo.toml`; ADR 0007.
