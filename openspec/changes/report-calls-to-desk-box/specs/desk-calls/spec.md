# Spec Delta

## Purpose

Defines how PingAgent tells the desk box that the PC is in a call.

## ADDED Requirements

### Requirement: A call is an app using the microphone
While desk reporting and `desk_calls` are on, the app SHALL treat the PC as
in a call when Windows records an app (not on `desk_call_ignore`) as using
the microphone now, and, for a desktop app, a process with its exe name is
running.

#### Scenario: Teams meeting
- **WHEN** new Teams opens the microphone for a meeting, muted or not
- **THEN** the PC is in a call, named `MSTeams`

#### Scenario: Crashed app
- **WHEN** a desktop app's record says it's on the microphone but it isn't running
- **THEN** the PC is not in a call

### Requirement: Calls posted at once
The app SHALL post `{"busy": true, "source": "mic", "detail": <app>}`
with the lock state within 10 seconds of a call starting, and
`{"busy": false}` within 10 seconds of it ending, and SHALL include the
current `busy` in every heartbeat.

#### Scenario: Meeting starts
- **WHEN** he joins a Teams meeting
- **THEN** the box receives `busy: true` within 10 seconds

### Requirement: Calls can be turned off
With `desk_calls` off, the app SHALL NOT read the microphone record and
SHALL leave `busy` out of its posts.

### Requirement: Only the app's name leaves the PC
The app SHALL send no meeting title, attendee, calendar entry or audio: only
busy or free and the app's exe or package name.

### Requirement: Menu line
During a call the tray menu SHALL read "Desk: in a call (<app>), sent".
