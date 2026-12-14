# 0005. Calls are judged by which apps are using the microphone

- Status: Accepted
- Date: 2026-12-14

## Context

The desk box quiets its drink reminder while the PC reports `busy`. The
owner wants that during Teams meetings, without connecting his work account
to anything (no Graph, no Outlook, no Microsoft sign-in) and without admin
rights on the PC.

## Decision

PingAgent reads Windows' record of microphone use
(`CapabilityAccessManager\ConsentStore\microphone`, HKCU and HKLM, packaged
apps and `NonPackaged`) every 5 seconds. An app whose `LastUsedTimeStop` is
0 and `LastUsedTimeStart` isn't is using the microphone now, and that is a
call. A desktop app only counts while a process with its exe name runs. Apps
on `desk_call_ignore` never count. Only busy or free and the app's name go to
the box. It's on whenever desk reporting is, unless `desk_calls` is off.

## Consequences

- Teams (muted too), Zoom, Meet in a browser and any other call app quiet the
  reminder with no setup.
- A call with the microphone turned off at the OS level isn't seen. Teams'
  local API could add that later.
- Something that holds the microphone without being a call (dictation) quiets
  reminders too, until it's put on `desk_call_ignore`.
- Any read that fails counts as no call, so faults err towards chiming.
