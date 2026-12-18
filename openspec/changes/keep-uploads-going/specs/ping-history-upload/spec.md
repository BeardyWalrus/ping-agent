# Spec Delta

## ADDED Requirements

### Requirement: The uploads can't stop for good
The ping history uploads SHALL carry on in later rounds when a round fails in
any way, and SHALL NOT wait more than 5 seconds for `netsh` in a round.

#### Scenario: netsh hangs
- **WHEN** `netsh wlan show interfaces` hasn't answered after 5 seconds
- **THEN** it's killed, the round's posts carry no `wifi`, and the history is still sent

#### Scenario: A round panics
- **WHEN** something in an upload round panics
- **THEN** the next round asks the box where to carry on from and sends what's newer
