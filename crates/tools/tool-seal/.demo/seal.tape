# seal: make a key pair, seal a note to its public key in armored form, peek at the
# ciphertext, and open it again to the terminal. The identity is made fresh in the
# recording's throwaway folder; only the start of its public key is shown, because a key of
# about 2,000 characters fills the screen. The bare echo ends the line that head -c leaves
# open. Each Wait matches text only a successful run prints, never text the typed command
# holds.
Output seal.gif
Source header.tape

Type "seal keygen -o key.txt > recipients.txt"
Sleep 300ms
Enter
Wait
Sleep 1s

Type "head -c 60 recipients.txt && echo"
Sleep 300ms
Enter
Wait+Screen /(?m)^age1pq1[0-9a-z]{53}$/
Sleep 1.5s

Type "seal encrypt --armor -R recipients.txt plan.txt"
Sleep 300ms
Enter
Wait+Screen /sealed plan\.txt -> plan\.txt\.age/
Sleep 1.5s

Type "head -n 3 plan.txt.age"
Sleep 300ms
Enter
Wait+Screen /BEGIN AGE ENCRYPTED FILE/
Sleep 1.5s

Type "seal decrypt -i key.txt -o - plan.txt.age"
Sleep 300ms
Enter
Wait+Screen /Launch plan: ship 2\.0/
Sleep 2.5s
