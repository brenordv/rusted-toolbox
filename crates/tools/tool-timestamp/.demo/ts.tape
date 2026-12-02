# ts: the current time, a Unix timestamp to a date, then a date back to a timestamp.
# header.tape sets TZ=UTC, so the local-time lines read the same on every machine.
# Each Wait matches text only a successful run prints, never text the typed command holds.
Output ts.gif
Source header.tape

Type "ts"
Sleep 300ms
Enter
Wait+Screen /Local Time: /
Sleep 1.5s

Type "ts 1703764800"
Sleep 300ms
Enter
Wait+Screen /UTC Time: 2023-12-28T12:00:00Z/
Sleep 1.5s

Type "ts 2023-12-28 12:00:00"
Sleep 300ms
Enter
Wait+Screen /Unix Timestamp: 1703764800/
Sleep 2s
