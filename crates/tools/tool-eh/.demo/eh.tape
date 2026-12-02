# eh: render three events from a template without sending them, then open the menu over the
# saved profiles and leave it with Esc. No event hub is contacted: the dry run reads no
# target, and the menu is cancelled before anything runs. Each Wait matches text only a
# successful run prints, never text the typed command holds.
Output eh.gif
Source header.tape

# The menu needs a saved profile, so hidden setup writes one into the tape's empty home: a
# made-up namespace with Entra ID sign-in, which stores no secret. The screen is cleared
# before anything is shown.
Hide
Type@10ms `mkdir -p "$HOME/.rusted-toolbox/eh/profiles/orders-demo" && printf '%s\n' '{"tool":"eh","schema_version":1,"target":{"namespace":"orders-demo.servicebus.windows.net","event_hub":"orders","auth":{"method":"credential","credential":{"kind":"developer-tools"}}}}' > "$HOME/.rusted-toolbox/eh/profiles/orders-demo/config.json" && clear`
Enter
Wait
Show

Type "cat order-template.json"
Sleep 300ms
Enter
Wait+Screen /(?m)^\{"seq"/
Sleep 1.5s

Type "eh send --template --dry-run -n 3 --body-file order-template.json"
Sleep 300ms
Enter
Wait+Screen /3 event\(s\) rendered, nothing sent/
Sleep 2s

Type "eh"
Sleep 300ms
Enter
Wait+Screen /orders-demo +namespace/
Sleep 2s
Escape
Wait+Screen /Cancelled; nothing ran/
Sleep 1.5s
