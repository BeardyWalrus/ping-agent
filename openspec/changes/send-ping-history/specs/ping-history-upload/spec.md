# Spec Delta

## Purpose

Defines how PingAgent sends its ping history to the desk box's Network page.

## ADDED Requirements

### Requirement: History sent while wanted
The app SHALL send history rows to `POST <desk_url>/api/net/pings` with the
desk token only while `desk_enabled` is on, `desk_url` is set, `desk_pings` is
on and `history_days` is above 0.

#### Scenario: Desk reporting off
- **WHEN** `desk_enabled` is off
- **THEN** nothing is posted to `/api/net/pings`

### Requirement: Carry on from the box's last time
Before sending for a host it hasn't sent for since start-up or since a
failure, the app SHALL post an empty batch and take the reply's `last`. It
SHALL then send only rows for the current host newer than `last`, and none
older than 7 days.

#### Scenario: First upload
- **WHEN** the box holds nothing for this PC and host
- **THEN** the app posts an empty batch, then the last 7 days of rows for the current host

#### Scenario: Box already has some
- **WHEN** the box's `last` is a time in the history
- **THEN** only rows after it are sent

### Requirement: Batches and failures
Rows SHALL go in posts of at most 2000. After a failed post the app SHALL
stop that round and ask for `last` again on the next.

#### Scenario: Box not answering
- **WHEN** a post fails
- **THEN** the next round starts with an empty batch
