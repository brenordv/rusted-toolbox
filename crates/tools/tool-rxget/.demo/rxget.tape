# rxget: pull every order id out of one day's service log, then each user once across all
# the logs, with the file each first appeared in. The second command quotes its glob so
# rxget expands it itself. Each Wait matches text only a successful run prints, never
# text the typed command holds.
Output rxget.gif
Source header.tape

Type `rxget -p 'order=(\d+)' service/2026-11-27.txt`
Sleep 300ms
Enter
Wait+Screen /(?m)^1045$/
Sleep 1.5s

Type `rxget -p 'user=(\w+)' -m unique-per-run -H 'service/*.txt'`
Sleep 300ms
Enter
Wait+Screen /28\.txt: emil/
Sleep 2.5s
