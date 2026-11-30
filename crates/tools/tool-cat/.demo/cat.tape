# cat: print a recipe, number its lines, then squeeze the blank lines and show tabs and
# line ends. Each Wait matches text only a successful run prints, never text the typed
# command holds. The terminal draws tabs as spaces, so the patterns match \s+.
Output cat.gif
Source header.tape

Type "cat recipe.txt"
Sleep 300ms
Enter
Wait+Screen /(?m)^3\.\s+Pour 250 ml/
Sleep 1.5s

Type "cat -n recipe.txt"
Sleep 300ms
Enter
Wait+Screen /6\s+3\.\s+Pour 250 ml/
Sleep 1.5s

Type "cat -sA recipe.txt"
Sleep 300ms
Enter
Wait+Screen /\^IPour 250 ml of water at 94 C\$/
Sleep 2s
