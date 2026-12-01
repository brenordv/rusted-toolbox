# gitignore: build a .gitignore for a small Rust and Python project from GitHub's templates,
# then show its first lines. Fetches the templates live, so the line counts follow upstream.
# Each Wait matches text only a successful run prints, never text the typed command holds.
Output gitignore.gif
Source header.tape

Type "gitignore --log-level info project"
Sleep 300ms
Enter
Wait+Screen /All done!/
Sleep 2s

Type "head -n 4 project/.gitignore"
Sleep 300ms
Enter
Wait+Screen /(?m)^__pycache__.$/
Sleep 2s
