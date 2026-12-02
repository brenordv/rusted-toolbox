# imgx: halve and grayscale both sample images with their progress bars, convert one to
# WebP, then list the three new files with lookup. Each bar ends on "Completed", so the
# second command waits for a third one. Each Wait matches text only a successful run
# prints, never text the typed command holds.
Output imgx.gif
Source header.tape

Type "imgx photos --resize 50 --grayscale"
Sleep 300ms
Enter
Wait+Screen /(?s)Completed.*Completed/
Sleep 1.5s

Type "imgx photos/sunset.png --convert webp"
Sleep 300ms
Enter
Wait+Screen /(?s)Completed.*Completed.*Completed/
Sleep 1.5s

Type `lookup files "*pct*" "*.webp" -p photos --no-progress`
Sleep 300ms
Enter
Wait+Screen /matches=3/
Sleep 2.5s
