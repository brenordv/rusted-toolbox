# csvn: show a CSV with empty cells, fill them with a default per column, and show the
# normalized copy. Each Wait matches text only a successful run prints, never text the
# typed command holds.
Output csvn.gif
Source header.tape

Type "cat people.csv"
Sleep 300ms
Enter
Wait+Screen /(?m)^,28,Boston$/
Sleep 1.5s

Type "csvn -f people.csv -v name=Unknown -v age=0 -v city=N/A"
Sleep 300ms
Enter
Wait+Screen /File processing completed/
Sleep 1.5s

Type "cat people_normalized.csv"
Sleep 300ms
Enter
Wait+Screen /Unknown,28,Boston/
Sleep 2.5s
