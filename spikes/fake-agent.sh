#!/bin/sh
set -eu
mode="${1:-interactive}"
if [ "$mode" = "hang" ]; then
  printf 'waiting forever\n'
  while :; do sleep 60; done
fi
if [ "$mode" = "headless" ]; then
  prompt="${2:-no prompt}"
  printf 'working on: %s\n' "$prompt"
  sleep 0.05
  printf 'done\n'
  exit 0
fi
printf 'fake-agent> '
while IFS= read -r line; do
  [ "$line" = "/exit" ] && exit 0
  printf 'received:%s\n' "$line"
  printf 'fake-agent> '
done
