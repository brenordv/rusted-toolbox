# diffcp: a first copy to a new server, a dry run after a change, the copy with its check, and four
# files at the same time. Needs diffcp-demo-server, the dev-only server on 127.0.0.1:2222 that takes
# the password "correct horse" (.demos/README.md has its build command). It keeps its files in the
# empty home of the tape, and it is slow on purpose, so that the progress bar can be seen.
Output diffcp.gif
Source header.tape

Hide
Type@10ms `mkdir photos && printf '%6000000s' '' > photos/lake.jpg && printf '%8000000s' '' > photos/forest.jpg`
Enter
Wait
Type@10ms `printf '%10000000s' '' > photos/river.jpg && printf '%12000000s' '' > photos/summit.jpg`
Enter
Wait
Type@10ms `TMPDIR="$HOME" timeout 120 diffcp-demo-server &`
Enter
Wait+Screen /listens on/
Type "clear"
Enter
Wait
Show

Type "diffcp -r -p -P 2222 --verbose docs tester@127.0.0.1:"
Sleep 300ms
Enter
Wait+Screen /Type yes to trust/
Sleep 3s
Type "yes"
Sleep 300ms
Enter
Wait+Screen /Password for/
Sleep 500ms
Type "correct horse"
Sleep 300ms
Enter
Wait+Screen /Copied 3 files/
Sleep 3s

Hide
Type "clear"
Enter
Wait
Show

Type `echo "Restart the service." >> docs/guide.md`
Sleep 300ms
Enter
Sleep 500ms
Type "diffcp -r -s -p -d -P 2222 docs tester@127.0.0.1:"
Sleep 300ms
Enter
Wait+Screen /Password for/
Sleep 500ms
Type "correct horse"
Sleep 300ms
Enter
Wait+Screen /Would copy 1 file/
Sleep 2s

Type "diffcp -r -s -c -t -P 2222 docs tester@127.0.0.1:"
Sleep 300ms
Enter
Wait+Screen /(?s)Password for.*Password for/
Sleep 500ms
Type "correct horse"
Sleep 300ms
Enter
Wait+Screen /Verified 1\./
Sleep 3s

Hide
Type "clear"
Enter
Wait
Show

Type "diffcp -r -w 4 --progress -P 2222 photos tester@127.0.0.1:"
Sleep 300ms
Enter
Wait+Screen /Password for/
Sleep 500ms
Type "correct horse"
Sleep 300ms
Enter
Wait+Screen@30s /Copied 4 files/
Sleep 3s

Hide
Type "kill %1; wait"
Enter
Wait
