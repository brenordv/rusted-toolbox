# qrcode: print a QR code for a short text in the terminal. Seven characters fit the
# smallest code (21 modules), whose 23 rows with the quiet zone fill the screen. The Wait
# matches a finder pattern's top row, which the typed command can't hold.
Output qrcode.gif
Source header.tape

Type "qrcode -t toolbox"
Sleep 300ms
Enter
Wait+Screen /██████████████/
Sleep 4s
