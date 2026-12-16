# Design

netsh's output is blocks of `Key : value` lines, one block per interface,
each starting with `Name`. The first block whose `State` is `connected` and
which has a valid address on a line ending in `BSSID` (`BSSID` on most
builds, `AP BSSID` on newer Windows 11) is used. `Rssi` is taken when it's a
dBm value; otherwise `Signal` (a percentage) is turned into dBm as
quality / 2 − 100, the mapping Windows itself uses. Split each line at its
first colon only, since the address has colons in it.

The uploader thread reads it once a round (a minute), only while the history
is being sent, and passes it to every post that round. The box keeps one
Wi-Fi row a minute per source, so sending it on each batch costs nothing.
English key names are assumed; a Windows in another language sends none.
