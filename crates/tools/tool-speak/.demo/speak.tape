# speak: the questions a first run asks, stopped with Ctrl+C before anything is saved. There
# is no speech server or sound device in a recording, so nothing is spoken, and the help is
# longer than one screen. Each Wait matches text only a successful run prints, never text
# the typed command holds.
Output speak.gif
Source header.tape

Type "speak 'The build is green.'"
Sleep 300ms
Enter
Wait+Screen /Speech server address:/
Sleep 800ms
Type "tts.example.local"
Sleep 500ms
Enter
Wait+Screen /Port \[10157\]/
Sleep 1.5s
Ctrl+C
Wait
Sleep 1.5s
