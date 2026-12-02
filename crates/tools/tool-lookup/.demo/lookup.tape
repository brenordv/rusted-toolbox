# lookup: search a small project for TODO notes, narrow the search to Markdown files, then
# find files by name. Every search names the project folder: this tape's working folder
# also holds the tape itself, which contains the search text. Each Wait matches text only
# a successful run prints, never text the typed command holds. `lookup files` prints
# absolute paths, so the recording shows the run folder's path under /tmp.
Output lookup.gif
Source header.tape

Type "lookup text todo -p project"
Sleep 300ms
Enter
Wait+Screen /4 matches\./
Sleep 2s

Type "lookup text todo -p project -e md"
Sleep 300ms
Enter
Wait+Screen /1 matches\./
Sleep 2s

Type `lookup files "*.md" -p project --no-progress`
Sleep 300ms
Enter
Wait+Screen /matches=3/
Sleep 2.5s
