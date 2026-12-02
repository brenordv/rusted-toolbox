# touch: create a file, create one with a set date, copy that date to a third, then list
# the three with their modification times. touch prints nothing on success, so the
# listing is the check: its Wait needs all three files with the times touch set. The
# listing uses ls -go, which leaves out the owner and group names.
Output touch.gif
Source header.tape

Type "touch notes.txt"
Sleep 300ms
Enter
Wait
Sleep 1s

Type `touch -d "2024-12-25 09:30" holiday.txt`
Sleep 300ms
Enter
Wait
Sleep 1s

Type "touch -r holiday.txt card.txt"
Sleep 300ms
Enter
Wait
Sleep 1s

Type "ls -go --time-style=long-iso *.txt"
Sleep 300ms
Enter
Wait+Screen /2024-12-25 09:30 card\.txt\n.*2024-12-25 09:30 holiday\.txt\n.*\d\d:\d\d notes\.txt/
Sleep 2.5s
