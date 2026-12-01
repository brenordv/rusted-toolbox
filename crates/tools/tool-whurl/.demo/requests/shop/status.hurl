# Checks that the shop API is up and captures its version.
GET http://127.0.0.1:4320/status.json
HTTP 200
[Asserts]
jsonpath "$.status" == "ok"
[Captures]
api_version: jsonpath "$.version"
