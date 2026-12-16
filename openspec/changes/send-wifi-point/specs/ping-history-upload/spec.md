# Spec Delta

## ADDED Requirements

### Requirement: The posts say which Wi-Fi point the PC is on
While the ping history is sent, each post SHALL carry the connected Wi-Fi
interface's access point address and signal as `wifi`, read from
`netsh wlan show interfaces` at most once a minute, and SHALL carry none when
no Wi-Fi interface is connected.

#### Scenario: On Wi-Fi
- **WHEN** netsh shows an interface connected to 38:86:F7:FA:4D:AB at -58 dBm
- **THEN** the round's posts carry `"wifi": {"bssid": "38:86:f7:fa:4d:ab", "rssi": -58}`

#### Scenario: On a cable
- **WHEN** no Wi-Fi interface is connected
- **THEN** the posts carry no `wifi`
