# Proposal: PingAgent tells the desk box when the PC is in a call

## Why

On Dec 14 the owner asked: "for the drink notifications, shouldnt it be
silent when im in a teams meeting? i thought the desktop ping agent could
read that info from my pc and then i dont get the bong just the display says
drink?"

The desk box (local-docker) has been ready for this since November: while
`POST /api/desk/presence` says `busy`, a drink reminder plays no chime. The
robot's screen shows the cup and "Drink", its base LEDs go blue, and the
coaster keeps its piezo quiet (local-docker's `app/desk.py`,
`docs/desk-presence.md`). But PingAgent only ever sends `locked`. Microphone
busy was listed under "Later, not in this change" in
`add-desk-lock-and-self-update`, and never built, so the box never hears
about a meeting and the reminder chimes.

## What changes

- **Calls from the microphone.** Every 5 seconds PingAgent reads Windows'
  record of which apps are using the microphone (no sign-in, no Teams
  setting, no admin rights). Any app using it now is a call. New Teams
  shows as `MSTeams`; Zoom, Meet in a browser and the rest count too, and a
  muted Teams call still counts because Teams keeps the microphone open.
- **Posted at once.** A call starting or ending posts straight away:
  `{"locked": false, "busy": true, "source": "mic", "detail": "MSTeams"}`,
  then `busy: false` when it ends. The 30-second heartbeat carries the
  current state too, so the box's 2-minute limit still covers sleep.
- **On by default.** A new `desk_calls` setting in config.json, on if
  missing, so the owner's copy starts reporting calls when it updates itself.
  `desk_call_ignore` lists apps that hold the microphone without being a call.
  The Settings window's tick box now reads "Tell the desk box when this PC
  is locked or in a call".
- **The tray menu** says "Desk: in a call (MSTeams), sent" during a call.

## Impact

- `src/calls.rs` (new): reading the microphone record and the process list,
  and deciding which app is in a call.
- `src/desk.rs`: the post's body carries `busy`; the reporter looks at the
  microphone every 5 seconds and posts on a change.
- `src/config.rs`: `desk_calls`, `desk_call_ignore`.
- `src/app.rs`: wiring, and the tick box's wording.
- `Cargo.toml`: windows-sys's ToolHelp feature; version 0.7.0.
- README: the new settings.
- `docs/adr/0005-calls-are-judged-by-the-microphone.md` (new).

Nothing changes on the box.
