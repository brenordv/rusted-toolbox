# jwt: show a token, decode its claims, then print them as JSON. token.txt holds a made-up
# HS256 token for a demo user, signed with the secret "demo-only-not-a-real-secret"; jwt
# doesn't check signatures. Each Wait matches text only a successful run prints, never
# text the typed command holds.
Output jwt.gif
Source header.tape

Type "cat token.txt"
Sleep 300ms
Enter
Wait+Screen /Ysbp0/
Sleep 1.5s

Type `jwt "$(cat token.txt)"`
Sleep 300ms
Enter
Wait+Screen /name: Demo User/
Sleep 2s

Type `jwt -p json "$(cat token.txt)"`
Sleep 300ms
Enter
Wait+Screen /"role": "tester"/
Sleep 2.5s
