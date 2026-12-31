#!/usr/bin/env bash
# Generates a client from the OpenAPI document of this commit, compiles it and
# lets it play a move and read an error of the server of this commit, or of the
# one at URL, the address before /v1.
#
#   tools/clients/check.sh kotlin|swift [URL]
#
# Needs Java and curl; for kotlin also Gradle, for swift also Swift 6.
set -euo pipefail

language=${1:?usage: tools/clients/check.sh kotlin|swift [URL]}
url=${2:-}
root=$(cd "$(dirname "$0")/../.." && pwd)
document=$root/crates/gomoku-api/src/openapi.json

# https://github.com/OpenAPITools/openapi-generator
version=7.29.0
checksum=e4eec5f1bb97f11f625822089f2cfe03fe3d8ac7e1fd7af23921bc39cc502139
cache=${XDG_CACHE_HOME:-$HOME/.cache}/gomoku-clients
generator=$cache/openapi-generator-cli-$version.jar

fail() {
  echo "FAILED: $1" >&2
  exit 1
}

if [ ! -f "$generator" ]; then
  mkdir -p "$cache"
  curl --silent --show-error --fail --location --retry 3 --output "$generator.part" \
    "https://repo1.maven.org/maven2/org/openapitools/openapi-generator-cli/$version/${generator##*/}"
  mv "$generator.part" "$generator"
fi
echo "$checksum  $generator" | sha256sum --check --quiet || fail "$generator has another checksum"

work=$(mktemp --directory)
server=
cleanup() {
  [ -z "$server" ] || kill "$server" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

generate() {
  java -jar "$generator" generate --input-spec "$document" --output "$work/generated" "$@" \
    >"$work/generate.log" 2>&1 || {
    cat "$work/generate.log" >&2
    fail "no client was generated"
  }
}

cp -r "$root/tools/clients/$language" "$work/play"
cd "$work/play"
case $language in
  kotlin)
    # Kotlin's Map has a `size`, so the generator would rename ours.
    generate --generator-name kotlin --name-mappings size=size
    cp -r "$work/generated/src/main/kotlin/org" src/main/kotlin/
    gradle --quiet --console=plain installDist
    play=(build/install/play/bin/play)
    ;;
  swift)
    generate --generator-name swift6 --additional-properties projectName=GomokuClient
    swift build
    play=(swift run --skip-build Play)
    ;;
  *) fail "unknown language $language" ;;
esac
echo "ok    the $language client compiles"

if [ -z "$url" ]; then
  cargo build --quiet --locked --manifest-path "$root/Cargo.toml" --package gomoku-api
  target=$(cargo metadata --no-deps --format-version 1 --manifest-path "$root/Cargo.toml" |
    sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
  url=http://127.0.0.1:${PORT:=8019}
  (cd "$root" && exec "$target/debug/gomoku-api" --port "$PORT") >"$work/server.log" 2>&1 &
  server=$!
  for _ in $(seq 50); do
    curl --silent --fail --output /dev/null "$url/healthz" && break
    sleep 0.1
  done
  # Otherwise something else may answer at the port.
  kill -0 "$server" 2>/dev/null || fail "no server: $(cat "$work/server.log")"
fi

"${play[@]}" "$url" || fail "the $language client cannot use the server"
echo "ok    the $language client plays a move and reads an error"
