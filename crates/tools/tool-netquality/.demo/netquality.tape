# netquality: run it with trace logging for its own module, so each connectivity check and
# the speed notification show, then stop it with Ctrl+C. The speed test is
# speedtest-stand-in, which prints a fixed Ookla-style result (55 of the expected 100 Mbps
# down) instead of downloading test data; the connectivity checks are real. Each Wait
# matches text only a successful run prints, never text the typed command holds.
Output netquality.gif
Source header.tape

Hide
Type@10ms `chmod +x speedtest-stand-in && clear`
Enter
Wait
Show

Type "RUST_LOG=netquality=trace netquality --config demo-settings.json"
Sleep 300ms
Enter
Wait+Screen@30s /Download: 55\.00 Mbps/
Wait+Screen@30s /cloudflare\.com.cdn-cgi.trace/
Sleep 1.5s
Ctrl+C
Wait+Screen /shutdown complete/
Sleep 2s
