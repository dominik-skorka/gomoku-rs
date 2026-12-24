#!/usr/bin/env bash
# Checks a built image of the REST API: it becomes healthy, answers a move,
# names its commit, does not run as root, reads its environment and stops at
# once.
#
#   tools/image/check.sh IMAGE [REVISION]
#
# With REVISION, the image must be of that commit.
set -euo pipefail

image=${1:?usage: tools/image/check.sh IMAGE [REVISION]}

container=$(docker run --detach --publish 127.0.0.1::8000 \
  --env GOMOKU_API__RATE_LIMIT_COMPUTE=2/hour \
  --env 'GOMOKU_API__TRUSTED_PROXIES=["0.0.0.0/0"]' "$image")
trap 'docker rm --force "$container" >/dev/null' EXIT

fail() {
  echo "FAILED: $1" >&2
  docker logs "$container" >&2
  exit 1
}

health=starting
for _ in $(seq 30); do
  health=$(docker inspect --format '{{.State.Health.Status}}' "$container")
  [ "$health" = starting ] || break
  sleep 1
done
[ "$health" = healthy ] || fail "health is $health"
echo "ok    healthy"

user=$(docker exec "$container" id -u)
[ "$user" != 0 ] || fail "runs as root"
echo "ok    runs as user $user"

address=$(docker port "$container" 8000/tcp)
label='{{index .Config.Labels "org.opencontainers.image.revision"}}'
revision=$(docker inspect --format "$label" "$image")
[ "$revision" = "${2:-$revision}" ] || fail "labelled $revision, expected $2"
reply=$(curl --silent --show-error --max-time 30 "http://$address/v1/brains/threat/settings") ||
  fail "no reply to a request for settings"
[[ $reply == *"\"revision\":\"$revision\""* ]] || fail "not of the commit $revision: $reply"
echo "ok    names the commit $revision"

body='{"board": {"size": 9}, "side_to_move": 1, "brain": "alphabeta"}'
# Asks for a move as the client $1 and expects the status $2.
move() {
  local reply
  reply=$(curl --silent --show-error --max-time 30 --write-out ' %{http_code}' \
    --header 'Content-Type: application/json' --header "X-Forwarded-For: $1" \
    --data "$body" "http://$address/v1/move") || fail "no reply to a move request"
  [ "${reply##* }" = "$2" ] || fail "expected status $2 for a move of $1, got $reply"
}
move 192.0.2.1 200
move 192.0.2.1 200
move 192.0.2.1 429
move 192.0.2.2 200
echo "ok    moves, limited per client behind a proxy"

start=$(date +%s%N)
docker stop --timeout 10 "$container" >/dev/null
milliseconds=$((($(date +%s%N) - start) / 1000000))
code=$(docker inspect --format '{{.State.ExitCode}}' "$container")
[ "$code" = 0 ] || fail "exit status $code"
[ "$milliseconds" -lt 1000 ] || fail "stopping took $milliseconds ms"
echo "ok    stopped in $milliseconds ms"
