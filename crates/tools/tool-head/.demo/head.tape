# head: the first lines of one file, the first two of two files with their name headers,
# then the obsolete -NUM form. Each Wait matches text only a successful run prints, never
# text the typed command holds.
Output head.gif
Source header.tape

Type "head -n 3 planets.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^Earth$/
Sleep 1.5s

Type "head -n 2 planets.txt moons.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^Phobos$/
Sleep 1.5s

Type "head -4 moons.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^Io$/
Sleep 2s
