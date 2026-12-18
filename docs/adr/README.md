# Architecture decision records

Lasting decisions about PingAgent, one per file. New features start with an
OpenSpec change under `openspec/changes/`; a decision that will outlive the
change gets a record here.

| No. | Decision | Status |
|---|---|---|
| [0001](0001-self-update-from-github-releases.md) | Updates itself from GitHub releases through its own installer | Accepted |
| [0002](0002-desk-notices-ride-on-the-presence-reply.md) | Desk notices ride on the presence reply and show as a tray notification | Partly superseded by 0003 |
| [0003](0003-desk-notices-stay-until-dismissed.md) | Desk notices show as a toast that stays until dismissed | Accepted |
| [0004](0004-ping-history-is-pushed-to-the-desk-box.md) | The ping history is pushed to the desk box, which keeps track of what it has | Accepted |
| [0005](0005-calls-are-judged-by-the-microphone.md) | Calls are judged by which apps are using the microphone | Accepted |
| [0006](0006-the-wifi-point-comes-from-netsh.md) | The Wi-Fi access point comes from netsh and rides on the ping posts | Accepted |
| [0007](0007-the-uploads-cannot-stop-for-good.md) | The uploads can't stop for good: netsh gets 5 s and a round can't end the thread | Accepted |
