# Design

`wifi::output_within` spawns the command with stdout piped and stdin and
stderr closed, reads stdout on its own thread (so a full pipe can't hold the
command up), and polls `try_wait` every 20 ms until the deadline. Past it the
child is killed and reaped and the answer is None, which a round already
treats as "no Wi-Fi to report". It's plain `std::process`, so it's tested on
Linux with `echo` and `sleep`.

`upload::guarded_round` wraps one round in `catch_unwind`. After a panic the
cached `last` from the box is dropped, so the next round asks the box afresh
instead of trusting state from a round that broke half way. The config lock
is read with `into_inner` when poisoned, since the config itself is whole.

Which of the two stopped the uploads on 18 Dec isn't known: the PC's own log
isn't reachable from here. Both are closed.
