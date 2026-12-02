# get-lines: print the error and warning lines of a server log, then write the lines for
# two other terms into one file per term and show both files. The file-writing run prints
# nothing; the next command's Wait checks its files. Each Wait matches text only a
# successful run prints, never text the typed command holds.
Output get-lines.gif
Source header.tape

Type "get-lines -f server.txt -s error,warn"
Sleep 300ms
Enter
Wait+Screen /payment provider returned 503/
Sleep 2s

Type "get-lines -f server.txt -s user,report -o found"
Sleep 300ms
Enter
Wait
Sleep 1s

Type "head found/*.txt"
Sleep 300ms
Enter
Wait+Screen /user bruno signed in/
Sleep 2.5s
