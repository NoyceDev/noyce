#!/bin/sh
# Runs a heavy command of a worker in WSL when its turn comes: sh .noyce/worker/turn.sh <command>
# Noyce is a Windows program here. It holds the place for as long as this script keeps the pipe
# to it open, so the place is free as soon as the script ends, however it ends. When Noyce
# cannot be asked, the command simply runs.
noyce=@NOYCE@
[ -z "$NOYCE_TURN" ] && [ -x "$noyce" ] && dir=$(mktemp -d) || exec "$@"
export NOYCE_TURN=1
if ! mkfifo "$dir/hold" "$dir/go"; then
  rm -rf "$dir"
  exec "$@"
fi
"$noyce" turn --hold "$@" <"$dir/hold" >"$dir/go" &
exec 3>"$dir/hold" 4<"$dir/go"
rm -rf "$dir"
read -r _ <&4
"$@" 3>&- 4<&-
code=$?
exec 3>&-
exit $code
