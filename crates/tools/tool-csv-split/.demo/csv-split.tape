# csv-split: split a 28-row CSV into parts of 10 rows with the header repeated in each,
# then show the first two lines of every part. Each Wait matches text only a successful
# run prints, never text the typed command holds.
Output csv-split.gif
Source header.tape

Type "csv-split -f people.csv -c -l 10 -o parts"
Sleep 300ms
Enter
Wait+Screen /Elapsed time/
Sleep 2s

Type "head -n 2 parts/*.csv"
Sleep 300ms
Enter
Wait+Screen /(?m)^Sam,22,Raleigh$/
Sleep 2.5s
