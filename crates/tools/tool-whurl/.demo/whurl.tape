# whurl: a request file that includes another, then the run against a local https serving
# the sample API, with the test summary. Each Wait matches text only a successful run
# prints, never text the typed command holds.
Output whurl.gif
Source header.tape

# https serves api/ on 127.0.0.1:4320 in the background for 45 seconds, long enough for the
# tape and short enough that a failed recording leaves nothing running for long. The double
# subshell keeps bash from printing job notices, and the screen is cleared before anything is
# shown.
Hide
Type@10ms `( (timeout 45 https -a api --port 4320 >/dev/null 2>&1 &) ) && clear`
Enter
Wait
Show

Type "cat requests/shop/order.hurl"
Sleep 300ms
Enter
Wait+Screen /(?m)^# @include status$/
Sleep 3s

# The run's output and the file together are longer than one screen.
Hide
Type "clear"
Enter
Wait
Show

# whurl finds a collection through WHURL_REQUEST_HOME or next to its own binary.
Type "WHURL_REQUEST_HOME=requests whurl run shop order --test"
Sleep 300ms
Enter
Wait+Screen /2.2 entries passed/
Sleep 3s
