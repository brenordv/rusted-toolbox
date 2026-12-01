# whisper: two tmux panes, a host waiting in the top one and a client connecting from the
# bottom one, then one message each way. Each Wait matches text only a successful run
# prints, never text the typed command holds: a received message shows with "<", a sent one
# with ">".
Output whisper.gif
Source header.tape

# Hidden setup starts tmux on its own socket with no config: the status bar is off (it would
# show the host name), the server exits as soon as no client is attached (so a failed or
# stopped recording leaves no tmux or whisper behind), and each pane runs bash without
# startup files, so it keeps the prologue's prompt and PATH and prints no login banner (a
# login shell would also set a prompt holding the user and host names). The panes are
# stacked so log lines keep the full width.
Hide
Type@10ms `tmux -f /dev/null -L whisper-demo new-session -s chat 'env PS1="> " bash --norc --noprofile' \; set-option -s exit-unattached on \; set-option -g status off \; split-window -v 'env PS1="> " bash --norc --noprofile' \; select-pane -U`
Enter
Sleep 1s
Show

Type "whisper --wait --log-level info"
Sleep 300ms
Enter
Wait+Screen@60s /Waiting for someone/
Sleep 1s

# Ctrl+B o moves to the other pane.
Ctrl+B
Type "o"
Type "whisper --connect 127.0.0.1:2428"
Sleep 300ms
Enter
Wait+Screen@60s /What's on your mind/
Sleep 1.5s

# The chat box starts in editing mode, so typing goes straight into it.
Type "Hi from the client"
Sleep 300ms
Enter
Wait+Screen /< Hi from the client/
Sleep 1.5s

Ctrl+B
Type "o"
Sleep 300ms
Type "Hello back from the host"
Sleep 300ms
Enter
Wait+Screen /< Hello back from the host/
Sleep 2.5s

# Ends the tmux server, and with it both whisper sessions, out of the recording.
Hide
Ctrl+B
Type ":kill-server"
Enter
Wait
