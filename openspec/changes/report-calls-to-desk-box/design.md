# Design: calls reported to the desk box

## Context

- The desk box takes `{"busy": bool, "locked": bool, "source", "detail"}` on
  `POST /api/desk/presence`. While busy and its "When busy" setting is Quiet
  (the default), a reminder lights the robot and shows "Drink" with no
  sound. A busy report older than 2 minutes counts as free.
- PingAgent already posts `locked` at once on a change and every 30 seconds,
  from its desk thread.
- The owner doesn't want his work account connected to anything here: no
  Microsoft Graph, no Outlook, no Microsoft sign-in.

## Decisions

### A call is an app using the microphone

See [ADR 0005](../../../docs/adr/0005-calls-are-judged-by-the-microphone.md).
Read `CapabilityAccessManager\ConsentStore\microphone` under HKCU and HKLM:
packaged apps directly under it, desktop apps under `NonPackaged`. In use
now means `LastUsedTimeStop` is 0 and `LastUsedTimeStart` isn't.

Options weighed:
- **Teams' local API** (`ws://127.0.0.1:8124`, Settings, Privacy, Manage
  API): says `isInMeeting` even with the mic off at the OS level, but it has
  to be switched on in Teams, paired during a meeting, and only knows Teams.
  Left for later if the microphone ever misses a meeting.
- **Teams' presence through Graph:** needs a work sign-in. Ruled out.
- **The camera too:** a meeting with the camera on always has the mic open
  in Teams, so it adds nothing.

### A desktop app counts only while it runs

A desktop app that crashes mid-call can leave Stop at 0 for good, which
would keep reminders quiet for good. So a desktop app's record counts only
while a process with its exe name is running. Packaged apps (new Teams)
aren't checked this way; their records are kept by the app platform.

### Any app, with an ignore list

Any app on the microphone counts, so Zoom or a browser call is quiet too.
`desk_call_ignore` in config.json takes apps that hold the mic without being
a call. It starts empty. Not in the Settings window: it's rarely needed.

### Checked every 5 seconds, posted on a change

The reporter's wait drops from the 30-second heartbeat to 5 seconds while
calls are reported, so a call reaches the box within about 5 seconds. A post
goes out only when the lock state or the call changes, or on the heartbeat.
Reading a few registry keys every 5 seconds costs nothing noticeable.

### On by default

`desk_calls` is on if missing, so the owner's copy reports calls as soon as
it updates itself, with nothing to set. With it off, `busy` is left out of
the body as before.

### Any failure is no call

A registry or process read that fails counts as no call, so a fault errs
towards the reminder chiming rather than going quiet.
