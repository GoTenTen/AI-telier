#!/bin/bash
# Builds and runs every test, in parallel parts: about a minute. Run from rust/.
# Anything printed besides "test result: ok" is a failure.
set -u
built=$(cargo build --bins --examples 2>&1) || { echo "$built" | grep -E "^error" -A14; exit 1; }
built=$(cargo test --no-run 2>&1) || { echo "$built" | grep -E "^error" -A14; exit 1; }
out=$(mktemp -d)
exe() { echo "$built" | grep -F "$1" | sed -E 's/.*\((.*)\).*/\1/' | tr '\\' '/'; }
run() {
  local exe=$1 parts=$2 tag=$3
  "$exe" --list 2>/dev/null | tr -d '\r' | grep ': test$' | sed 's/: test$//' > "$out/$tag.list"
  for i in $(seq 0 $((parts - 1))); do
    awk -v n="$parts" -v i="$i" 'NR%n==i' "$out/$tag.list" > "$out/$tag.$i.names"
    (timeout 150 "$exe" --exact $(cat "$out/$tag.$i.names") > "$out/$tag.$i.out" 2>&1; echo "exit $?" >> "$out/$tag.$i.out") &
  done
}
run "$(exe 'src\lib.rs')" 1 lib
run "$(exe 'tests\atelier.rs')" 6 atelier
run "$(exe 'tests\startup.rs')" 1 startup
run "$(exe 'tests\window.rs')" 8 window
wait
grep -hE "^test result|^exit [^0]|FAILED|panicked" -A1 "$out"/*.out | grep -vE "^--|^$|^exit 0" | cut -c1-400
! grep -qE "^exit [^0]" "$out"/*.out
