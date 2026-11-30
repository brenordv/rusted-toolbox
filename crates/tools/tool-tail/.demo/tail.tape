# tail: the last lines of a build log, then follow it while a hidden background job
# appends three lines, and stop with Ctrl+C. Each Wait matches text only a successful run
# prints, never text the typed command holds.
Output tail.gif
Source header.tape

# The writer starts before the first visible command and sleeps long enough for tail -f
# to be running when the lines arrive. The double subshell keeps bash from printing job
# notices, and the last line is split across a printf argument so the typed text never
# matches the final Wait. The screen is cleared before anything is shown.
Hide
Type@10ms `( (sleep 6; printf '[09:00:31] package release\n'; sleep 1; printf '[09:00:33] upload artifacts\n'; sleep 1; printf '[09:00:36] deploy %s\n' finished) >> build.txt & ) && clear`
Enter
Wait
Show

Type "tail -n 2 build.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^\[09:00:19\] run 318 tests$/
Sleep 1.5s

Type "tail -f build.txt"
Sleep 300ms
Enter
Wait+Screen /deploy finished/
Sleep 1.5s
Ctrl+C
Wait
Sleep 1.5s
