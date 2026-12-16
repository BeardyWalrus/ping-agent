# Send the Wi-Fi access point with the ping history

## Why

On 16 Dec 2026 the PC and the evening recorder lost pings to the router in
the same minutes. The desk box's Network page knows which Wi-Fi unit each
board is on, but not the PC's, so it couldn't say whether they share a unit.

## What Changes

- Once an upload round, PingAgent reads `netsh wlan show interfaces` (no console
  window) and, when an interface is connected, adds
  `"wifi": {"bssid": "aa:bb:cc:dd:ee:ff", "rssi": -58}` to its posts to the
  box's `POST /api/net/pings` (local-docker ADR 0221). RSSI comes from netsh's
  Rssi line, or from its Signal percentage where that's all it gives.
- A PC on a cable sends no `wifi`.
- Version 0.8.0.

## Impact

`src/wifi.rs` (new), `src/upload.rs`, `src/app.rs`, `src/main.rs`; ADR 0006.
