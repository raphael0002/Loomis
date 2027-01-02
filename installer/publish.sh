#!/usr/bin/env bash
# Adds what jobs of this run have built to the release of this tag, with its checksums. Only in
# release.yml, and never twice at the same time: SHA256SUMS.txt is read, changed and written back.
#   installer/publish.sh <artifact>... [-- <artifact to add last>]
# GH_TOKEN may read this run, DOWNLOADS_TOKEN may write to LOOMIS_DOWNLOADS.
set -euo pipefail

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
downloads() { GH_TOKEN=$DOWNLOADS_TOKEN gh release "$1" "$GITHUB_REF_NAME" -R "$LOOMIS_DOWNLOADS" "${@:2}"; }

while [ $# -gt 0 ] && [ "$1" != -- ]; do
  gh run download "$GITHUB_RUN_ID" -R "$GITHUB_REPOSITORY" --name "$1" --dir files
  shift
done
downloads download --pattern SHA256SUMS.txt
files=(files/*)
for file in "${files[@]}"; do
  awk -v file="${file#files/}" '{ name = $2; sub(/^\*/, "", name) } name != file' SHA256SUMS.txt > sums
  mv sums SHA256SUMS.txt
done
(cd files && sha256sum -- *) >> SHA256SUMS.txt
downloads upload --clobber -- "${files[@]}" SHA256SUMS.txt

if [ $# -gt 1 ]; then
  gh run download "$GITHUB_RUN_ID" -R "$GITHUB_REPOSITORY" --name "$2" --dir last
  downloads upload --clobber -- last/*
fi
