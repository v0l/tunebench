#!/usr/bin/env bash
set -u
cd "$(dirname "$0")/.."
owned='lumina-video|glass_bench|hwmedia'
fail=0
if grep -nE "^\[patch" Cargo.toml crates/*/Cargo.toml; then fail=1; fi
if grep -nE "($owned).*branch *=" Cargo.toml crates/*/Cargo.toml; then fail=1; fi
for repo in $(echo "$owned" | tr '|' ' '); do
  revs=$(grep -hE "git = \"[^\"]*$repo" Cargo.toml crates/*/Cargo.toml | grep -oE 'rev = "[0-9a-f]+"' | sort -u | wc -l)
  if [ "$revs" -gt 1 ]; then echo "$repo: $revs revs in manifests"; fail=1; fi
  sources=$(grep -oE "source = \"git\+[^\"]*$repo[^\"]*\"" Cargo.lock | sort -u | wc -l)
  if [ "$sources" -gt 1 ]; then echo "$repo: $sources sources in Cargo.lock"; fail=1; fi
done
exit $fail
