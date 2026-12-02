#!/bin/sh
# Prints how many words the library knows.
set -eu
words=$(wc -l < ../lib/dist/vocabulary.txt | tr -d ' ')
echo "the vocabulary holds $words words"
