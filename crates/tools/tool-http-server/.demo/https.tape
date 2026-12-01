# https: serve the sample site, then stop the server with Ctrl+C. At --log-level info the
# server logs a line when it shuts down, which is the success check for the stop; the browser
# clip (browser/https.mjs) shows the site itself. Each Wait matches text only a successful run
# prints, never text the typed command holds.
Output https.gif
Source header.tape

Type "https -a site --port 4318 --log-level info"
Sleep 300ms
Enter
Wait+Screen /Server running at http:/
Sleep 2.5s

Ctrl+C
Wait+Screen /Shutdown signal received, stopping server/
Wait
Sleep 2s
