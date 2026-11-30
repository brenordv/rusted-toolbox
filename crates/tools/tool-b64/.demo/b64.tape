# b64: encode a sample file, decode it back through a pipe, then encode inline text.
# Each Wait matches text only a successful run prints, never text the typed command holds.
Output b64.gif
Source header.tape

Type "b64 motto.txt"
Sleep 300ms
Enter
Wait+Screen /U21hbGwgdG9vbHMsIHNoYXJwIGVkZ2VzLgo=/
Sleep 1.5s

Type "b64 motto.txt | b64 --decode"
Sleep 300ms
Enter
Wait+Screen /(?m)^Small tools, sharp edges\.$/
Sleep 1.5s

Type "b64 --text 'hello, toolbox'"
Sleep 300ms
Enter
Wait+Screen /aGVsbG8sIHRvb2xib3g=/
Sleep 2s
