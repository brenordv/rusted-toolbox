# mock: one value of several data types. The values are random, so each Wait matches the
# shape of the value on the line right after its command (the screen joins its rows with
# newlines), never text the typed command holds.
Output mock.gif
Source header.tape

Type "mock person.full-name"
Sleep 300ms
Enter
Wait+Screen /full-name\n\p{Lu}\S* \p{Lu}/
Sleep 1s

Type "mock person.email"
Sleep 300ms
Enter
Wait+Screen /email\n\S+@\S+\.\w+/
Sleep 1s

Type "mock internet.password --length 16"
Sleep 300ms
Enter
Wait+Screen /(?m)length 16\n\S{16}$/
Sleep 1s

Type "mock random.integer --min 1 --max 6"
Sleep 300ms
Enter
Wait+Screen /(?m)max 6\n[1-6]$/
Sleep 1s

Type "mock random.color-hex"
Sleep 300ms
Enter
Wait+Screen /color-hex\n#[0-9a-fA-F]{6}/
Sleep 1s

Type "mock random.guid"
Sleep 300ms
Enter
Wait+Screen /guid\n[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-/
Sleep 1s

Type "mock commerce.product"
Sleep 300ms
Enter
Wait+Screen /product\n\p{Lu}/
Sleep 2s
