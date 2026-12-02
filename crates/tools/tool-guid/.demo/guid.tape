# guid: one guid, five at once, then the all-zeros guid. The clipboard flag isn't shown,
# since a recording has no clipboard to show it with.
# Each Wait matches text only a successful run prints, never text the typed command holds.
Output guid.gif
Source header.tape

Type "guid"
Sleep 300ms
Enter
Wait+Screen /(?m)^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/
Sleep 1.5s

Type "guid --multiple 5"
Sleep 300ms
Enter
Wait+Screen /(?m)(^[0-9a-f-]{36}\n){4}^[0-9a-f-]{36}$/
Sleep 1.5s

Type "guid --empty"
Sleep 300ms
Enter
Wait+Screen /00000000-0000-0000-0000-000000000000/
Sleep 2s
