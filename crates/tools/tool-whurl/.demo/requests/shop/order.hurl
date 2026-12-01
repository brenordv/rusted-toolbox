# @include status

GET http://127.0.0.1:4320/orders/1042.json
X-Api-Version: {{api_version}}
HTTP 200
[Asserts]
jsonpath "$.item" == "coffee beans"
