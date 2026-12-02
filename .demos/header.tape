# Shared settings and hidden prologue for every demo tape.
#
# A tape opens with its own `Output <stem>.gif` line, then `Source header.tape`. VHS
# inlines this file at that spot, so the Set lines below count as the tape's settings
# and the hidden block runs before the first recorded frame. record.sh copies this file
# next to each tape in the tape's run folder.

Set Shell bash
Set FontSize 18
Set Width 1000
Set Height 600
Set Padding 20
Set WindowBar Colorful
Set TypingSpeed 40ms

# The prologue points HOME at the tape's own empty home, puts the built tools first on
# PATH, sets a plain "> " prompt and a fixed time zone (so clock output reads the same
# on every machine), moves into the tape's copy of its .demo folder, and writes the
# marker record.sh checks for. Each ${VAR:?} stops the chain when record.sh didn't set
# the variable: "prologue-ok" then never prints, the Wait below times out, and VHS fails
# before anything is recorded. The marker text is split across a printf argument so the
# typed line itself never matches the Wait.
Hide
Type@10ms `export HOME="${DEMO_HOME:?}" PATH="${DEMO_BIN:?}:$PATH" PS1='> ' TZ=UTC && cd "${DEMO_DIR:?}" && printf 'ok\n' > "$HOME/.demo-prologue" && printf 'prologue-%s\n' ok`
Enter
Wait+Screen /prologue-ok/
Type "clear"
Enter
Wait
Show
