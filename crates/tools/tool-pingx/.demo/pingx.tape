# pingx: three pings to 127.0.0.1 with the summary, then the same as CSV. Needs an ICMP
# socket for the recording user (Ubuntu's net.ipv4.ping_group_range allows every group).
# Each Wait matches text only a successful run prints, never text the typed command holds.
Output pingx.gif
Source header.tape

Type "pingx 127.0.0.1 -c 3 -i 0.5"
Sleep 300ms
Enter
Wait+Screen /3 packets transmitted, 3 received/
Sleep 1.5s

Type "pingx 127.0.0.1 -c 2 -i 0.5 -o csv"
Sleep 300ms
Enter
Wait+Screen /(?m)^stats,2,2,0\.0$/
Sleep 2s
