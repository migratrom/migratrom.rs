#!/usr/bin/env bash
#
# Release migratrom to crates.io and tag the published commit.
#
# Usage:
#   ./scripts/publish.sh
#
# Before running, authenticate with crates.io (for example, `cargo login`) and
# ensure `main` is clean and matches `origin/main`. The script checks for an
# unused `v<workspace-version>` tag, runs formatting, Clippy, and workspace
# tests, then publishes the core crate followed by the SQLite, PostgreSQL, and
# Turso adapters. It waits for the core crate to propagate through crates.io
# before publishing adapters that depend on it.
#
# If a crate version was already published during an interrupted release, the
# script prompts before skipping it. It never rolls back a published crate or
# a created tag: inspect crates.io and Git, resolve the partial release, then
# rerun the script from a clean checkout.

set -Eeuo pipefail

readonly CRATES_IO_API="https://crates.io/api/v1/crates"
# crates.io rejects API requests without a User-Agent header (HTTP 403).
readonly CRATES_IO_USER_AGENT="migratrom-publish-script (https://github.com/migratrom/migratrom.rs)"
readonly REGISTRY_POLL_INTERVAL_SECONDS=5
readonly REGISTRY_POLL_ATTEMPTS=25

current_step="initializing release"
already_published_packages=()

fail() {
  printf 'Error: %s\n' "$*" >&2
  report_failure
  exit 1
}

report_failure() {
  printf 'Release failed while %s.\n' "$current_step" >&2
  printf 'No rollback was performed; inspect crates.io and Git before resuming.\n' >&2
}

on_error() {
  local exit_code=$?

  printf '\n' >&2
  report_failure
  exit "$exit_code"
}
trap on_error ERR

note() {
  printf '\n==> %s\n' "$*"
}

require_command() {
  command -v "$1" >/dev/null 2>&1 || fail "required command not found: $1"
}

workspace_version() {
  awk '
    /^\[workspace\.package\]$/ { in_workspace_package = 1; next }
    /^\[/ { in_workspace_package = 0 }
    in_workspace_package && $1 == "version" {
      match($0, /"[^"]+"/)
      if (RSTART) {
        print substr($0, RSTART + 1, RLENGTH - 2)
        exit
      }
    }
  ' Cargo.toml
}

package_is_published() {
  local package="$1"
  local http_status

  http_status="$(curl --silent --show-error --location --output /dev/null \
    --user-agent "$CRATES_IO_USER_AGENT" \
    --write-out '%{http_code}' "$CRATES_IO_API/$package/$VERSION")" \
    || fail "could not query crates.io for $package $VERSION"

  case "$http_status" in
    200) return 0 ;;
    404) return 1 ;;
    *) fail "crates.io returned HTTP $http_status while checking $package $VERSION" ;;
  esac
}

confirm_skip() {
  local package="$1"
  local response

  if [[ ! -t 0 ]]; then
    fail "$package $VERSION is already published; recovery requires an interactive terminal"
  fi

  read -r -p "$package $VERSION is already published. Skip it? [y/N] " response
  [[ "$response" =~ ^([Yy]|[Yy][Ee][Ss])$ ]]
}

should_skip() {
  local package="$1"
  local published_package

  # Bash 3.2 (macOS) treats "${arr[@]}" on an empty array as an unbound
  # variable under `set -u`; the `+` expansion yields nothing in that case.
  for published_package in ${already_published_packages[@]+"${already_published_packages[@]}"}; do
    [[ "$published_package" == "$package" ]] && return 0
  done

  return 1
}

check_registry_status() {
  local package

  current_step="checking crates.io package availability"
  for package in migratrom migratrom-sqlite migratrom-postgres migratrom-turso; do
    if package_is_published "$package"; then
      if confirm_skip "$package"; then
        already_published_packages+=("$package")
      else
        fail "refusing to continue with an already-published $package $VERSION"
      fi
    fi
  done
}

publish_or_skip() {
  local package="$1"

  if should_skip "$package"; then
    note "Skipping already-published $package $VERSION"
    return
  fi

  current_step="publishing $package $VERSION"
  note "$current_step"
  cargo publish --locked -p "$package"
}

wait_for_core_crate() {
  local attempt

  current_step="waiting for migratrom $VERSION to become available on crates.io"
  for ((attempt = 1; attempt <= REGISTRY_POLL_ATTEMPTS; attempt++)); do
    if package_is_published migratrom; then
      note "migratrom $VERSION is available on crates.io"
      return
    fi

    if ((attempt < REGISTRY_POLL_ATTEMPTS)); then
      printf 'Waiting for crates.io propagation (%d/%d)...\n' \
        "$attempt" "$REGISTRY_POLL_ATTEMPTS"
      sleep "$REGISTRY_POLL_INTERVAL_SECONDS"
    fi
  done

  fail "migratrom $VERSION did not become available on crates.io within two minutes"
}

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repo_root="$(cd "$script_dir/.." && pwd -P)"
cd "$repo_root"

current_step="checking required commands"
for command in cargo curl git; do
  require_command "$command"
done

VERSION="$(workspace_version)"
[[ -n "$VERSION" ]] || fail "could not determine [workspace.package] version from Cargo.toml"
TAG="v$VERSION"

current_step="checking Git working tree"
[[ -z "$(git status --porcelain)" ]] || fail "working tree must be clean before publishing"

current_step="checking release branch"
[[ "$(git branch --show-current)" == "main" ]] || fail "releases must be run from the main branch"

current_step="fetching origin/main"
git fetch --quiet origin main
[[ "$(git rev-parse HEAD)" == "$(git rev-parse origin/main)" ]] \
  || fail "main must match origin/main before publishing"

current_step="checking release tag"
if git show-ref --tags --verify --quiet "refs/tags/$TAG"; then
  fail "local tag $TAG already exists"
fi
remote_tag_refs="$(git ls-remote --tags origin "refs/tags/$TAG")" \
  || fail "could not query origin for tag $TAG"
if [[ -n "$remote_tag_refs" ]]; then
  fail "remote tag $TAG already exists"
fi

check_registry_status

current_step="running formatting checks"
note "$current_step"
cargo fmt --all --check

current_step="running Clippy"
note "$current_step"
cargo clippy --workspace --all-targets -- -D warnings

current_step="running workspace tests"
note "$current_step"
cargo test --workspace

publish_or_skip migratrom
wait_for_core_crate
publish_or_skip migratrom-sqlite
publish_or_skip migratrom-postgres
publish_or_skip migratrom-turso

current_step="creating annotated tag $TAG"
note "$current_step"
git tag -a "$TAG" -m "Release $TAG"

current_step="pushing tag $TAG to origin"
note "$current_step"
git push origin "$TAG"

note "Release $TAG completed successfully"
