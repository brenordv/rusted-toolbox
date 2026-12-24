# mqtt: read a topic filter while a hidden background job publishes three readings, stop with
# Ctrl+C, publish one message and watch the broker confirm it, then export the archive. Needs
# an MQTT broker on 127.0.0.1:1883 (mosquitto from Ubuntu's apt in WSL and in the Demos
# workflow). Each Wait matches text only a successful run prints, never text the typed command
# holds.
Output mqtt.gif
Source header.tape

# Every command names the data folder demo-data, which the hidden setup empties here and the
# hidden end removes, so the export counts only this recording's messages. The publisher
# starts before the first visible command and sleeps long enough for the reader to be
# subscribed when the readings arrive. Each publish runs under timeout: with no broker, the
# publisher ends instead of outliving the recording. The double subshell keeps bash from
# printing job notices. The screen is cleared before anything is shown.
Hide
Type@10ms `rm -rf demo-data && ( (sleep 5; for t in 21.4 21.9 22.3; do timeout 10 mqtt publish -H 127.0.0.1 -b demo-data -t demo/greenhouse/temperature -m "$t"; sleep 1; done) >/dev/null 2>&1 & ) && clear`
Enter
Wait
Show

Type "mqtt read -H 127.0.0.1 -b demo-data -t 'demo/greenhouse/#'"
Sleep 300ms
Enter
Wait+Screen /temperature\s+22\.3/
Sleep 1.5s
Ctrl+C
Wait+Screen /Read ended/
Sleep 1.5s

Type "mqtt publish -H 127.0.0.1 -b demo-data -t demo/greenhouse/heater -m on"
Sleep 300ms
Enter
Wait+Screen /Confirmed: 1/
Sleep 1.5s

Type "mqtt export -b demo-data -f json --export-folder demo-out"
Sleep 300ms
Enter
Wait+Screen /Exported: 3/
Sleep 2s

Hide
Type@10ms "rm -rf demo-data && clear"
Enter
Wait
