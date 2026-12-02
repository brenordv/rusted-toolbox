# mqtt: read a topic while a hidden background job posts three readings to it, stop with
# Ctrl+C, then post one message and watch the broker acknowledge it. Needs an MQTT broker on
# 127.0.0.1:1883 (mosquitto from Ubuntu's apt in WSL and in the Demos workflow). Each Wait
# matches text only a successful run prints, never text the typed command holds.
Output mqtt.gif
Source header.tape

# The poster starts before the first visible command and sleeps long enough for the reader
# to be subscribed when the readings arrive. mqtt post retries until the broker acknowledges,
# so each post runs under timeout: with no broker, the poster ends instead of outliving the
# recording. The double subshell keeps bash from printing job notices, and the reader's Wait
# matches a whole line, which the typed text never is. The screen is cleared before anything
# is shown.
Hide
Type@10ms `( (sleep 5; for t in 21.4 21.9 22.3; do timeout 10 mqtt post -o 127.0.0.1 -t demo/greenhouse/temperature -m "$t"; sleep 1; done) >/dev/null 2>&1 & ) && clear`
Enter
Wait
Show

Type "mqtt read -o 127.0.0.1 -t demo/greenhouse/temperature"
Sleep 300ms
Enter
Wait+Screen /(?m)^22\.3$/
Sleep 1.5s
Ctrl+C
Wait
Sleep 1s

Type "mqtt --log-level info post -o 127.0.0.1 -t demo/greenhouse/heater -m on"
Sleep 300ms
Enter
Wait+Screen /publication acknowledged/
Sleep 2s
