# wc: the counts of one file, two files with their total, the characters, bytes, and display
# width of accented text, then the lines of a pipe. Each Wait matches a full line of output,
# never text the typed command holds.
Output wc.gif
Source header.tape

Type "wc haiku.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^ *3 +13 +67 haiku\.txt$/
Sleep 1.5s

Type "wc haiku.txt menu.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^ *5 +18 +97 total$/
Sleep 1.5s

Type "wc -m -c -L menu.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^26 30 12 menu\.txt$/
Sleep 1.5s

Type "cat haiku.txt | wc -l"
Sleep 300ms
Enter
Wait+Screen /(?m)^3$/
Sleep 2s
