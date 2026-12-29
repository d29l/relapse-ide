# Test script for dev/hidden.sh: the filters of the output. Needs an empty suggest.lua open.
fail() { echo "FAIL $*"; shot failed; exit 1; }
file=$lib/suggest.lua
# Copies the list through its menu into the editor, without the times.
listed() {
  drive rclick:330,897 wait:300 click:350,942 wait:200 click:700,400 key:ctrl+a key:ctrl+v key:ctrl+s wait:400
  local got; got=$(sed 's/^\[..:..\] //' "$file" | paste -sd ' ')
  [ "$got" = "$2" ] || fail "$1: $got"
  echo "ok   $1"
}
drive click:700,400 'type:print("one") warn("two") error("three") print("Apple") warn("apple pie") ' key:f5 wait:900; shot all
listed "everything" 'Sent to Default [Default] one [Default] two [Default] three [Default] Apple [Default] apple pie'
drive click:1210,861 wait:300; shot warnings
listed "only warnings" '[Default] two [Default] apple pie'
drive click:1390,861 type:PIE wait:300; shot typed
listed "warnings with a word" '[Default] apple pie'
drive click:1390,861 key:ctrl+a type:zzz wait:300; shot nothing
drive key:escape wait:300 click:1270,861 wait:300
listed "only errors" '[Default] three'
drive click:1143,861 wait:300
listed "everything again" 'Sent to Default [Default] one [Default] two [Default] three [Default] Apple [Default] apple pie'
