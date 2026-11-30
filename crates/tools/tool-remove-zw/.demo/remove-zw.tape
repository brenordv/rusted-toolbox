# remove-zw: show the invisible characters in a pasted note with cat -v, preview the
# cleanup, clean the folder in place, check it, and show the note again. Each Wait matches
# text only a successful run prints, never text the typed command holds.
Output remove-zw.gif
Source header.tape

# The dirty note is written here instead of being committed, so every invisible
# character in it is spelled out: a UTF-8 BOM, then U+200B, U+200C, and U+2060 inside
# "Friday", "Ana", and "first". bash's printf expands \u escapes in a UTF-8 locale.
Hide
Type@10ms `printf '\xef\xbb\xbfShip it on Fri​day.\nCall A‌na fi⁠rst.\n' > notes/pasted.txt && clear`
Enter
Wait
Show

Type "cat -v notes/pasted.txt"
Sleep 300ms
Enter
Wait+Screen /M-oM-;M-\?Ship it on FriM-b/
Sleep 2s

Type "remove-zw --dry-run notes"
Sleep 300ms
Enter
Wait+Screen /Dry run: 1 would modify/
Sleep 2s

Type "remove-zw --in-place notes"
Sleep 300ms
Enter
Wait
Sleep 1s

Type "remove-zw --check notes"
Sleep 300ms
Enter
Wait+Screen /Check: 0 would modify, 2 unchanged/
Sleep 1.5s

Type "cat -v notes/pasted.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^Ship it on Friday\.$/
Sleep 2.5s
