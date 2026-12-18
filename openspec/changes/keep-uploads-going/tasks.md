# Tasks

## 1. Uploads can't stop for good

- [x] 1.1 `src/wifi.rs`: run netsh through `output_within` with a 5 s limit; verify tests for an answer, a hang and a command that can't start
- [x] 1.2 `src/upload.rs`: `guarded_round` catches a panic and reads a poisoned lock; verify tests
- [x] 1.3 Version 0.8.1
- [ ] 1.4 On the PC: after the self-update to build 53, the desk box's Network page shows Your PC's pings again
