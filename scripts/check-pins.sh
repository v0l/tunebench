#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
owned='lumina-video|glass_bench|hwmedia'
fail=0
if grep -nE "^\[patch" Cargo.toml crates/*/Cargo.toml; then fail=1; fi
if grep -nE "($owned).*branch *=" Cargo.toml crates/*/Cargo.toml; then fail=1; fi
for dep in $(grep -hoE "git = \"[^\"]*($owned)[^\"]*\"" Cargo.toml crates/*/Cargo.toml | sort -u); do
  revs=$(grep -hE "$dep" Cargo.toml crates/*/Cargo.toml | grep -oE 'rev = "[0-9a-f]+"' | sort -u | wc -l)
  if [ "$revs" -ne 1 ]; then echo "$dep: $revs revs"; fail=1; fi
done
for name in $(grep -oE "name = \"($owned)[a-z_-]*\"" Cargo.lock | sort -u | cut -d'"' -f2); do
  n=$(awk -v n="$name" '$0=="name = \""n"\""{getline; getline; print}' Cargo.lock | sort -u | wc -l)
  if [ "$n" -gt 1 ]; then echo "$name: $n sources in Cargo.lock"; fail=1; fi
done
exit $fail
