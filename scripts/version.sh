#!/usr/bin/env bash
# Prints the version of this checkout, which all crates share, and fails if
# Cargo.lock has another one.  CI compares it with the target branch and with
# the title of a release (actions/component-release in gomoku-deploy).
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n '/^\[workspace\.package\]$/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
[ -n "$version" ] || { echo "Cargo.toml has no version in [workspace.package]" >&2; exit 1; }
# Packages of this workspace are the ones without a source.
locked=$(awk -v RS= '/^\[\[package\]\]/ && !/\nsource = / { match($0, /\nversion = "[^"]*"/); print substr($0, RSTART + 12, RLENGTH - 13) }' Cargo.lock | sort -u)
[ "$locked" = "$version" ] || { echo "Cargo.toml says $version, Cargo.lock says ${locked//$'\n'/ and }" >&2; exit 1; }
echo "$version"
