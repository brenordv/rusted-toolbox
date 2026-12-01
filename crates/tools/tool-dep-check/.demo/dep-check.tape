# dep-check: check an old chrono and the latest serde against OSV.dev, deps.dev, and the
# GitHub Advisory Database. Asks the services live, so the advisories and scores follow
# them; chrono 0.4.19 keeps the report on one screen (18 rows on 2026-11-30). The Wait
# matches text only a successful run prints, never text the typed command holds.
Output dep-check.gif
Source header.tape

Type "dep-check -e cargo chrono@0.4.19 serde"
Sleep 300ms
Enter
Wait+Screen@30s /2 packages: 1 vulnerable, 1 clean/
Sleep 4s
