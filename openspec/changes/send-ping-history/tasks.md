# Tasks

## 0. Before any code

- [x] 0.1 The owner asked for the ping monitor's results in local-docker to diagnose his network
- [x] 0.2 Agree the endpoint with local-docker (`POST /api/net/pings`, its ADR 0140)

## 1. Uploading

- [x] 1.1 `sample`, `body`, `pings_url`, and verify a test for reply, timeout and error rows and the body shape
- [x] 1.2 `parse_last`, and verify tests for null, a time, a missing `last`, a bad `last` and a non-JSON reply
- [x] 1.3 `round`: ask, then send rows after `last` for the current host, in batches, and verify tests for a first upload (8-day-old row and another host's row left out), carrying on after the box's `last`, batches, a failure asking again, a new host asking again, and nothing sent when off
- [x] 1.4 `post` with the desk token, a timeout and no redirects, and verify a test against a local server for 200 and 401

## 2. Wiring

- [x] 2.1 `desk_pings` setting, default on, kept as it is by the Settings save
- [x] 2.2 The upload thread starts with the app
- [x] 2.3 README and ADR 0004; version 0.6.0

## 3. After release

- [ ] 3.1 The box's Network page shows the PC's pings once the PC is on 0.6.0
