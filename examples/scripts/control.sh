#!/usr/bin/env shell-cli
if test -f README.md; then
  echo has-readme
else
  echo no-readme
fi

for x in a b c; do
  echo item-$x
done

if [ -d crates ]; then
  echo has-crates
fi
