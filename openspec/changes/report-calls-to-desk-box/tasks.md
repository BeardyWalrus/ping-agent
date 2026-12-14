# Tasks

## 0. Before any code

- [ ] 0.1 Agree this change with the owner

## 1. Calls

- [x] 1.1 `src/calls.rs`: the microphone record (user and machine hives, packaged and desktop apps), the running-process check, the ignore list, and verify tests for Teams on the mic, nobody on it, a crashed desktop app and ignored apps
- [x] 1.2 `src/desk.rs`: `busy`, `source` and `detail` in the body when calls are reported; the reporter checks every 5 s and posts at once on a change, and verify tests for a call starting and ending and for calls turned off
- [x] 1.3 `src/config.rs`: `desk_calls` (on if missing) and `desk_call_ignore`, and verify tests for old files and tidying
- [x] 1.4 Tray menu line, the Settings tick box's wording, README

## 2. Release

- [ ] 2.1 Merge, let CI publish; the owner's copy updates itself
- [ ] 2.2 Verify on the desktop: joining a Teams meeting shows Busy on the box's dashboard within seconds, and a reminder during it shows "Drink" with no chime
